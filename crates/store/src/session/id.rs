use std::{fmt, io, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::{Result, StoreError, fsio};

/// Lower-case letters, digits, `-` and `_`, so it is the same file name on every system.
/// New ones sort by the time they were made.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

impl SessionId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 48 bits of time and 80 random bits, in Crockford's base 32: a ULID in lower case.
    pub(crate) fn new() -> io::Result<Self> {
        const DIGITS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
        let mut bytes = [0; 16];
        bytes[6..].copy_from_slice(&fsio::random::<10>()?);
        let bits = u128::from(fsio::now_ms() & 0xffff_ffff_ffff) << 80 | u128::from_be_bytes(bytes);
        Ok(Self((0..26).rev().map(|i| DIGITS[(bits >> (i * 5) & 31) as usize] as char).collect()))
    }
}

impl FromStr for SessionId {
    type Err = StoreError;

    fn from_str(text: &str) -> Result<Self> {
        let id = text.to_ascii_lowercase();
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        if id.is_empty() || id.len() > 64 || !id.bytes().all(allowed) {
            return Err(StoreError::BadSessionId(text.chars().take(80).collect()));
        }
        Ok(Self(id))
    }
}

impl TryFrom<String> for SessionId {
    type Error = StoreError;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> Self {
        id.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE-046: ids don't collide, and sort by the time they were made.
    #[test]
    fn new_ids_are_unique_and_sort_by_time() {
        let first = SessionId::new().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let mut ids: Vec<_> = (0..10_000).map(|_| SessionId::new().unwrap()).collect();
        assert!(ids.iter().all(|id| id > &first && id.as_str().len() == 26));
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 10_000);
        assert!(first.as_str().parse::<SessionId>().is_ok());
    }

    /// STATE-029, STATE-145, STATE-146, STATE-147: an id is one file name on every disk.
    #[test]
    fn only_plain_ids_are_accepted() {
        let uuid = "6F9619FF-8B86-D011-B42D-00CF4FC964FF";
        assert_eq!(uuid.parse::<SessionId>().unwrap().as_str(), uuid.to_lowercase());
        let long = "a".repeat(65);
        for bad in
            ["", "a/b", "a\\b", "..", "a\u{2215}b", "caf\u{e9}", "cafe\u{301}", "a b", "a\0", &long, "con."]
        {
            assert!(bad.parse::<SessionId>().is_err(), "{bad:?}");
        }
    }
}
