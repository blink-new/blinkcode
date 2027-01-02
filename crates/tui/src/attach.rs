//! Images and files that are dropped on the window or pasted as a path.

use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};

use blinkcode_protocol::within_reach;

use crate::{composer::Chip, format, small::Small, terminal::base64};

/// Providers refuse larger images, and then every later message with them too.
const MAX_IMAGE: u64 = 3_700_000;

/// What became of a dropped file.
#[derive(Debug, Clone, PartialEq)]
pub enum Dropped {
    /// With the small picture, where the terminal can draw one.
    Image(Chip, Option<Small>),
    /// Not an image: named in the prompt, and read by the agent when it needs it.
    File(String),
    Refused(String),
}

/// The paths in a paste that is nothing but paths, as terminals write them when files are
/// dropped: quoted, with backslashes, as `file://` addresses, several with spaces between.
pub fn paths(text: &str) -> Vec<String> {
    let text = text.trim();
    let looks_right =
        text.starts_with(['/', '~', '\'', '"', '\\']) || text.starts_with("file://") || is_drive(text);
    if !looks_right || text.len() > 16 * 1024 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        // Windows paths have backslashes that aren't escapes.
        let words =
            if is_drive(line.trim_start_matches(['"', '\''])) { split_windows(line) } else { split(line) };
        let Some(words) = words else { return Vec::new() };
        out.extend(words.into_iter().map(|word| from_address(&word)));
    }
    let is_path = |path: &String| path.starts_with(['/', '~', '\\']) || is_drive(path);
    if out.iter().all(is_path) { out } else { Vec::new() }
}

fn is_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/')
}

/// Words as a shell reads them. `None` when a quote is left open.
pub fn split(line: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote, mut has_word) = (Vec::new(), String::new(), None, false);
    let mut letters = line.trim().chars();
    while let Some(letter) = letters.next() {
        match (quote, letter) {
            (Some(open), _) if letter == open => quote = None,
            (None, '\'' | '"') => (quote, has_word) = (Some(letter), true),
            (None | Some('"'), '\\') => word.push(letters.next()?),
            (None, _) if letter.is_whitespace() => {
                if has_word || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                has_word = false;
            }
            _ => word.push(letter),
        }
    }
    if has_word || !word.is_empty() {
        words.push(word);
    }
    quote.is_none().then_some(words)
}

/// Terminals on Windows quote with either sign, or not at all.
fn split_windows(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    let Some(quote) = line.chars().next().filter(|letter| matches!(letter, '"' | '\'')) else {
        return Some(vec![line.to_owned()]);
    };
    let parts: Vec<_> = line.split(quote).collect();
    // Text outside the quotes is only the space between two files.
    let is_clean = parts.len() % 2 == 1 && parts.iter().step_by(2).all(|part| part.trim().is_empty());
    is_clean.then(|| parts.iter().skip(1).step_by(2).map(|part| (*part).to_owned()).collect())
}

fn from_address(word: &str) -> String {
    let Some(path) = word.strip_prefix("file://") else { return word.to_owned() };
    let path = path.strip_prefix("localhost").unwrap_or(path);
    let mut bytes = Vec::new();
    let mut rest = path.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = (*first == b'%' && tail.len() >= 2)
            .then(|| std::str::from_utf8(&tail[..2]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok()))
            .flatten();
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Read dropped files. `None` when one of them doesn't exist: then it was text after all.
pub fn read(paths: &[String], draws: bool) -> Option<Vec<Dropped>> {
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    let real = |path: &String| match path.strip_prefix('~') {
        Some(rest) if rest.starts_with(['/', '\\']) => format!("{home}{rest}"),
        _ => path.clone(),
    };
    let real: Vec<_> = paths.iter().map(real).collect();
    real.iter()
        .all(|path| within_reach(path).is_some_and(|path| Path::new(path).exists()))
        .then(|| real.iter().map(|path| read_one(path, draws)).collect())
}

fn read_one(path: &str, draws: bool) -> Dropped {
    let name =
        Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into());
    let is_file = fs::metadata(path).is_ok_and(|data| data.is_file());
    let mut start = Vec::new();
    let read = is_file && File::open(path).and_then(|file| file.take(64).read_to_end(&mut start)).is_ok();
    let media_type = match kind(&start) {
        Some(Kind::Supported(media_type)) if read => media_type,
        Some(Kind::Other(what)) if read => {
            return Dropped::Refused(format!(
                "{name} is a {what} image. Models read PNG, JPEG, GIF and WebP"
            ));
        }
        _ => return Dropped::File(path.to_owned()),
    };
    let size = fs::metadata(path).map_or(0, |data| data.len());
    if size > MAX_IMAGE {
        let size = format::bytes(size);
        return Dropped::Refused(format!("{name} is too large for a model: {size}, and the limit is 3.7 MB"));
    }
    match fs::read(path) {
        Ok(bytes) if is_whole(media_type, &bytes) => {
            image(Chip::image(&name, path, media_type, base64(&bytes)), &bytes, draws)
        }
        Ok(_) => Dropped::Refused(format!("{name} is cut off or damaged, so it wasn't added")),
        Err(error) => Dropped::Refused(format!("{name}: {error}")),
    }
}

/// `draws` when the terminal can show it.
fn image(chip: Chip, bytes: &[u8], draws: bool) -> Dropped {
    let small = draws.then(|| Small::of(bytes)).flatten();
    Dropped::Image(chip.with_picture(small.as_ref()), small)
}

/// A picture that was copied, and is in no file.
pub fn picture(name: &str, bytes: &[u8], draws: bool) -> Dropped {
    match kind(bytes) {
        Some(Kind::Supported(_)) if bytes.len() as u64 > MAX_IMAGE => Dropped::Refused(format!(
            "The picture is too large for a model: {}, and the limit is 3.7 MB",
            format::bytes(bytes.len() as u64)
        )),
        Some(Kind::Supported(media_type)) => {
            image(Chip::image(name, "", media_type, base64(bytes)), bytes, draws)
        }
        _ => Dropped::Refused("The picture in the clipboard is of a kind that models can't read".to_owned()),
    }
}

enum Kind {
    Supported(&'static str),
    Other(&'static str),
}

/// Also one that no model can read.
pub fn is_picture(bytes: &[u8]) -> bool {
    kind(bytes).is_some()
}

/// By the content. A name can say anything.
fn kind(start: &[u8]) -> Option<Kind> {
    Some(match start {
        [0x89, b'P', b'N', b'G', ..] => Kind::Supported("image/png"),
        [0xff, 0xd8, 0xff, ..] => Kind::Supported("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Kind::Supported("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Kind::Supported("image/webp"),
        [b'B', b'M', ..] => Kind::Other("BMP"),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Kind::Other("TIFF"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'h' | b'm', ..] => Kind::Other("HEIC"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', ..] => Kind::Other("AVIF"),
        _ => return None,
    })
}

fn is_whole(media_type: &str, bytes: &[u8]) -> bool {
    match media_type {
        "image/png" => bytes.windows(4).rev().take(4_096).any(|window| window == b"IEND"),
        "image/jpeg" => bytes.windows(2).rev().take(4_096).any(|window| window == [0xff, 0xd9]),
        "image/webp" => {
            let said = bytes.get(4..8).and_then(|size| size.try_into().ok()).map_or(0, u32::from_le_bytes);
            bytes.len() as u64 >= u64::from(said) + 8
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TUI-199, TUI-200, TUI-201
    #[test]
    fn dropped_paths_are_recognised() {
        let cases: [(&str, &[&str]); 13] = [
            (r"/tmp/My\ File\ (1).png", &["/tmp/My File (1).png"]),
            (r"'/tmp/it'\''s.png'", &["/tmp/it's.png"]),
            (r#""C:\a b.png""#, &[r"C:\a b.png"]),
            (r"C:\a b.png", &[r"C:\a b.png"]),
            (r"'C:\a b.png'", &[r"C:\a b.png"]),
            (r#""C:\a.png" "D:\b c.png""#, &[r"C:\a.png", r"D:\b c.png"]),
            ("file:///tmp/a%20b.png", &["/tmp/a b.png"]),
            ("/a.png /b.png\n'/c d.png' ", &["/a.png", "/b.png", "/c d.png"]),
            ("~/x.png", &["~/x.png"]),
            ("fix the loader for /etc/ssl/logo.png", &[]),
            ("/exit please, it's late", &[]),
            ("", &[]),
            ("https://a.b/c.png", &[]),
        ];
        for (text, wanted) in cases {
            assert_eq!(paths(text), wanted, "{text}");
        }
    }

    /// TUI-202, TUI-203
    #[test]
    fn only_images_a_model_can_read_are_added() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            fs::write(&path, bytes).unwrap();
            read(&[path.display().to_string()], false).unwrap().remove(0)
        };
        let png = b"\x89PNG\r\n\x1a\n....IEND\xaeB`\x82";
        assert!(matches!(file("good.png", png), Dropped::Image(..)));
        assert!(matches!(file("cut.png", &png[..10]), Dropped::Refused(why) if why.contains("cut off")));
        assert!(matches!(file("text.png", b"hello"), Dropped::File(_)));
        assert!(matches!(file("old.png", b"II\x2a\x00rest"), Dropped::Refused(why) if why.contains("TIFF")));
        assert!(matches!(file("notes.pdf", b"%PDF-1.7"), Dropped::File(_)));
        let huge = [png.as_slice(), &vec![0; 4_000_000]].concat();
        assert!(matches!(file("huge.png", &huge), Dropped::Refused(why) if why.contains("too large")));
        assert_eq!(read(&["/no/such/file.png".to_owned()], false), None);
    }
}
