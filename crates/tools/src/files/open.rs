//! Opening a file: only regular ones, at a size that was looked at first, and by what is in
//! it, not by its name.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use blinkcode_api::{ToolContext, ToolError};

use crate::{place::Place, tool::Shared};

/// Files in `/proc` say they are empty and are not.
const SIZE_UNKNOWN: u64 = 1024 * 1024;

pub struct Opened {
    pub file: File,
    pub size: u64,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text(Encoding),
    /// PNG, JPEG, GIF, WebP or BMP.
    Image,
    Pdf,
    /// What to call it, and how to look inside.
    Binary(&'static str, &'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Mark,
    Utf16Le,
    Utf16Be,
}

pub fn failed(shared: &Shared, path: &Place, context: &ToolContext, error: &std::io::Error) -> ToolError {
    if error.kind() == std::io::ErrorKind::NotFound {
        return crate::paths::missing(path, &shared.folder(context), context);
    }
    ToolError::Failed(format!("{}: {error}", shared.shown(path, context)))
}

pub fn open(path: &Place) -> std::io::Result<Opened> {
    let is_file = |about: std::fs::Metadata| {
        let no_file = || std::io::Error::other("this is a device, a pipe or a socket, not a file");
        about.is_file().then_some(about).ok_or_else(no_file)
    };
    // Looked at before opening too: opening a device can do something.
    is_file(std::fs::symlink_metadata(path.real())?)?;
    let mut file = path.open()?;
    let about = is_file(file.metadata()?)?;
    let mut start = Vec::with_capacity(8192);
    (&mut file).take(8192).read_to_end(&mut start)?;
    file.seek(SeekFrom::Start(0))?;
    let size = if about.len() == 0 && !start.is_empty() { SIZE_UNKNOWN } else { about.len() };
    Ok(Opened { file, size, kind: kind(&start) })
}

/// Somebody took away the right to write this file, on purpose or by a version control that
/// wants to be asked first. Replacing it anyway would go behind their back.
pub fn writable(path: &Path, name: &str) -> Result<(), ToolError> {
    if !std::fs::metadata(path).is_ok_and(|about| about.permissions().readonly()) {
        return Ok(());
    }
    Err(ToolError::Failed(format!(
        "{name} is write-protected and was left as it is. In a project under Perforce, `p4 edit {name}` opens it. \
         Otherwise ask the person before you take the protection away."
    )))
}

/// A file that grows while we read ends where it ended when we opened it.
pub fn read_all(opened: Opened) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(usize::try_from(opened.size).unwrap_or(0));
    opened.file.take(opened.size).read_to_end(&mut bytes)?;
    Ok(bytes)
}

const OTHER_IMAGE: &str = "Turn it into PNG with a command first, such as `sips` or `magick`.";
const ARCHIVE: &str = "List it with a command, such as `unzip -l` or `tar -tf`.";
const PROGRAM: &str = "Look at it with a command, such as `file`, `strings` or `objdump`.";
const DATA: &str = "Read it with a command, such as a short Python script.";

pub fn kind(start: &[u8]) -> Kind {
    let is = |magic: &[u8]| start.starts_with(magic);
    let at = |from: usize, magic: &[u8]| start.get(from..).is_some_and(|rest| rest.starts_with(magic));
    if is(b"\x89PNG\r\n\x1a\n") || is(b"\xff\xd8\xff") || is(b"GIF87a") || is(b"GIF89a") {
        return Kind::Image;
    }
    if (is(b"RIFF") && at(8, b"WEBP")) || (is(b"BM") && at(6, &[0; 4]) && start.len() > 26) {
        return Kind::Image;
    }
    if start.windows(5).take(1024).any(|window| window == b"%PDF-") {
        return Kind::Pdf;
    }
    if is(b"\xef\xbb\xbf") {
        return Kind::Text(Encoding::Utf8Mark);
    }
    if is(b"\xff\xfe") && !is(b"\xff\xfe\0\0") {
        return Kind::Text(Encoding::Utf16Le);
    }
    if is(b"\xfe\xff") {
        return Kind::Text(Encoding::Utf16Be);
    }
    if !start.contains(&0) && !is(b"\x1f\x8b") && !is(b"PK\x03\x04") {
        return Kind::Text(Encoding::Utf8);
    }
    let (name, hint) = if at(4, b"ftyphei") || at(4, b"ftypmif1") || at(4, b"ftypavif") {
        ("a HEIC or AVIF picture", OTHER_IMAGE)
    } else if is(b"II*\0") || is(b"MM\0*") {
        ("a TIFF picture", OTHER_IMAGE)
    } else if is(b"PK\x03\x04") {
        ("a zip archive or an Office file", ARCHIVE)
    } else if is(b"\x1f\x8b") || is(b"BZh") || is(b"\xfd7zXZ") || is(b"\x28\xb5\x2f\xfd") {
        ("a compressed file", ARCHIVE)
    } else if is(b"SQLite format 3\0") {
        ("an SQLite database", "Query it with `sqlite3`.")
    } else if is(b"\x7fELF") || is(b"MZ") || is(b"\xcf\xfa\xed\xfe") || is(b"\xca\xfe\xba\xbe") {
        ("a compiled program or library", PROGRAM)
    } else if is(b"PAR1") {
        ("a Parquet table", DATA)
    } else if at(4, b"ftyp") || is(b"ID3") || is(b"OggS") || is(b"RIFF") || is(b"\x1aE\xdf\xa3") {
        ("audio or video", "Look at it with `ffprobe`.")
    } else {
        ("a binary file", PROGRAM)
    };
    Kind::Binary(name, hint)
}

/// The text of a whole file, or `None` when its bytes are not in this encoding.
pub fn decode(bytes: &[u8], encoding: Encoding) -> Option<String> {
    let wide = |read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|pair| read(*pair)).collect();
        bytes.len().is_multiple_of(2).then(|| String::from_utf16(&units).ok()).flatten()
    };
    match encoding {
        Encoding::Utf8 => std::str::from_utf8(bytes).ok().map(str::to_owned),
        Encoding::Utf8Mark => std::str::from_utf8(&bytes[3..]).ok().map(str::to_owned),
        Encoding::Utf16Le => wide(u16::from_le_bytes),
        Encoding::Utf16Be => wide(u16::from_be_bytes),
    }
}

pub fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Mark => [b"\xef\xbb\xbf", text.as_bytes()].concat(),
        Encoding::Utf16Le => {
            [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect()
        }
        Encoding::Utf16Be => {
            [0xfe, 0xff].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_content() {
        assert_eq!(kind(b"fn main() {}"), Kind::Text(Encoding::Utf8));
        assert_eq!(kind(b""), Kind::Text(Encoding::Utf8));
        assert_eq!(kind(b"\xff\xfeh\0i\0"), Kind::Text(Encoding::Utf16Le));
        assert_eq!(kind(b"\x89PNG\r\n\x1a\nrest"), Kind::Image);
        assert_eq!(kind(b"%PDF-1.7"), Kind::Pdf);
        assert!(matches!(kind(b"PK\x03\x04rest"), Kind::Binary("a zip archive or an Office file", _)));
        assert!(matches!(kind(b"a\0b"), Kind::Binary("a binary file", _)));
    }

    #[test]
    fn every_encoding_survives_a_round_trip() {
        for encoding in [Encoding::Utf8, Encoding::Utf8Mark, Encoding::Utf16Le, Encoding::Utf16Be] {
            let bytes = encode("größe 🦀\r\n", encoding);
            assert_eq!(decode(&bytes, encoding).unwrap(), "größe 🦀\r\n");
        }
        assert_eq!(decode(b"caf\xe9", Encoding::Utf8), None);
    }
}
