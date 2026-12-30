//! Paths as text that JSON and SQLite can hold, without losing one that is not Unicode.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serializer};

/// No path contains a zero byte, so nothing else can begin like this.
const RAW: &str = "\0";

pub(crate) fn to_text(path: &Path) -> String {
    if let Some(text) = path.to_str() {
        return text.to_owned();
    }
    #[cfg(unix)]
    let raw = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(windows)]
    let raw: Vec<u8> =
        std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).flat_map(u16::to_be_bytes).collect();
    format!("{RAW}{}", crate::fsio::hex(&raw))
}

pub(crate) fn from_text(text: &str) -> PathBuf {
    let Some(hex) = text.strip_prefix(RAW) else { return text.into() };
    let digits: Vec<u8> = hex.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    let (pairs, _) = digits.as_chunks::<2>();
    let raw: Vec<u8> = pairs.iter().map(|[a, b]| a << 4 | b).collect();
    #[cfg(unix)]
    return std::ffi::OsString::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(&raw))
        .into();
    #[cfg(windows)]
    {
        let (units, _) = raw.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|&unit| u16::from_be_bytes(unit)).collect();
        <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&units).into()
    }
}

pub(crate) fn serialize<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&to_text(path))
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<PathBuf, D::Error> {
    Ok(from_text(&String::deserialize(from)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE-101, STATE-195.
    #[test]
    fn every_path_comes_back() {
        #[cfg(unix)]
        let odd: PathBuf = std::ffi::OsString::from(
            <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"a\xff/b\xc3"),
        )
        .into();
        #[cfg(windows)]
        let odd: PathBuf =
            <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[0x61, 0xd800, 0x62])
                .into();
        for path in [odd, "plain/é日.txt".into(), "".into()] {
            assert_eq!(from_text(&to_text(&path)), path);
        }
    }
}
