//! Secrets longer than one entry of a keychain takes. Windows takes 1,280 characters, and the
//! tokens of a sign-in are often longer.
//!
//! The entry itself then says where the parts are. New parts get new names and the entry changes
//! last, so that somebody who reads meanwhile, or a crash, never sees a mixture.

use std::time::Duration;

use sha2::{Digest, Sha256};

/// Where single entries go.
pub(crate) trait Entries {
    fn get(&self, name: &str) -> Result<Option<String>, String>;
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    /// Fine when there is none.
    fn remove(&self, name: &str) -> Result<(), String>;
}

/// The error for a value of which a part is missing. The keychain of Windows can lose one.
pub(crate) const DAMAGED: &str = "the entry is damaged";
/// How often a part that isn't there is looked for.
const LOOKS: usize = 25;
const BETWEEN: Duration = Duration::from_millis(20);

/// No key and no JSON begins like this.
const MARK: &str = "blinkcode-parts:";

/// The names of the parts, when this entry is about parts.
fn parts_of(account: &str, entry: &str) -> Option<Vec<String>> {
    let (id, count) = entry.strip_prefix(MARK)?.split_once(':')?;
    let count: usize = count.parse().ok().filter(|count| *count <= 1_000)?;
    Some((0..count).map(|part| format!("{account}/{id}/{part}")).collect())
}

pub(crate) fn read(entries: &impl Entries, account: &str) -> Result<Option<String>, String> {
    // Somebody may have written a new one and taken these parts away. Then the entry names others.
    for _ in 0..LOOKS {
        let Some(entry) = entries.get(account)? else { return Ok(None) };
        let Some(parts) = parts_of(account, &entry) else { return Ok(Some(entry)) };
        let parts: Option<Vec<String>> =
            parts.iter().map(|part| entries.get(part)).collect::<Result<_, _>>()?;
        if let Some(parts) = parts {
            return Ok(Some(parts.concat()));
        }
        std::thread::sleep(BETWEEN);
    }
    Err(DAMAGED.into())
}

/// `most` is counted as Windows does, in units of UTF-16.
pub(crate) fn write(entries: &impl Entries, account: &str, secret: &str, most: usize) -> Result<(), String> {
    let before = entries.get(account)?.and_then(|entry| parts_of(account, &entry)).unwrap_or_default();
    let mut now = Vec::new();
    if secret.encode_utf16().count() <= most {
        entries.set(account, secret)?;
    } else {
        let parts = split(secret, most);
        let hash = Sha256::digest(secret);
        let id: String = hash.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
        let entry = format!("{MARK}{id}:{}", parts.len());
        now = parts_of(account, &entry).ok_or("it is too long")?;
        for (name, part) in now.iter().zip(parts) {
            entries.set(name, part)?;
        }
        entries.set(account, &entry)?;
    }
    before.iter().filter(|part| !now.contains(part)).try_for_each(|part| entries.remove(part))
}

pub(crate) fn remove(entries: &impl Entries, account: &str) -> Result<(), String> {
    let parts = entries.get(account)?.and_then(|entry| parts_of(account, &entry)).unwrap_or_default();
    entries.remove(account)?;
    parts.iter().try_for_each(|part| entries.remove(part))
}

fn split(text: &str, most: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (at, letter) in text.char_indices() {
        if size + letter.len_utf16() > most {
            parts.push(&text[start..at]);
            (start, size) = (at, 0);
        }
        size += letter.len_utf16();
    }
    parts.push(&text[start..]);
    parts
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::BTreeMap};

    const MOST: usize = 60;

    #[derive(Default)]
    struct Small(RefCell<BTreeMap<String, String>>);

    impl Entries for Small {
        fn get(&self, name: &str) -> Result<Option<String>, String> {
            Ok(self.0.borrow().get(name).cloned())
        }
        fn set(&self, name: &str, value: &str) -> Result<(), String> {
            if value.encode_utf16().count() > MOST {
                return Err("too long".into());
            }
            self.0.borrow_mut().insert(name.into(), value.into());
            Ok(())
        }
        fn remove(&self, name: &str) -> Result<(), String> {
            self.0.borrow_mut().remove(name);
            Ok(())
        }
    }

    #[test]
    fn a_long_secret_comes_back_whole_and_leaves_nothing() {
        let entries = Small::default();
        let (short, long, other) = ("x".repeat(MOST), "a🙂é".repeat(200), "b".repeat(500));
        for secret in [&short, &long, &long, &other, &short, &long] {
            write(&entries, "me", secret, MOST).unwrap();
            assert_eq!(read(&entries, "me").unwrap().as_ref(), Some(secret));
            let parts = secret.encode_utf16().count().div_ceil(MOST);
            let kept = entries.0.borrow().len();
            assert!(
                if parts == 1 { kept == 1 } else { kept > parts && kept <= parts + 3 },
                "{kept} for {parts}"
            );
        }
        remove(&entries, "me").unwrap();
        assert!(entries.0.borrow().is_empty());
        assert_eq!(read(&entries, "me").unwrap(), None);
    }

    /// Another window writes between the look at the entry and the look at its parts.
    #[test]
    fn a_reader_gets_the_old_one_or_the_new_one() {
        struct Changing(Small, std::cell::Cell<bool>);
        impl Entries for Changing {
            fn get(&self, name: &str) -> Result<Option<String>, String> {
                if name.contains('/') && !self.1.replace(true) {
                    write(&self.0, "me", &"b".repeat(200), MOST)?;
                }
                self.0.get(name)
            }
            fn set(&self, name: &str, value: &str) -> Result<(), String> {
                self.0.set(name, value)
            }
            fn remove(&self, name: &str) -> Result<(), String> {
                self.0.remove(name)
            }
        }
        let entries = Small::default();
        write(&entries, "me", &"a".repeat(200), MOST).unwrap();
        assert_eq!(read(&Changing(entries, false.into()), "me").unwrap(), Some("b".repeat(200)));
    }

    #[test]
    fn a_missing_part_is_said() {
        let entries = Small::default();
        write(&entries, "me", &"a".repeat(200), MOST).unwrap();
        let part = entries.0.borrow().keys().find(|name| name.contains('/')).unwrap().clone();
        entries.remove(&part).unwrap();
        assert_eq!(read(&entries, "me").unwrap_err(), "the entry is damaged");
    }
}
