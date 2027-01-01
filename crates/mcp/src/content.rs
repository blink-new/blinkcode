//! Turning what a server answers into what a model reads.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use blinkcode_protocol::ToolContent;
use rmcp::model::{CallToolResult, ContentBlock, ResourceContents};
use serde_json::{Value, json};

use crate::text::{clean, one_line, shortened};

/// Picture formats every model with eyes can read, and the most a provider takes.
const PICTURES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const MAX_PICTURE: usize = 5 * 1024 * 1024;
const MAX_PICTURES: usize = 20;
/// No server can ask for more than this, whatever it says about its tool.
const MOST_CHARACTERS: usize = 500_000;
const KEEP_FILES: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Where results go that are too large, or that no model can read.
#[derive(Debug, Clone)]
pub(crate) struct Shelf {
    folder: PathBuf,
    limit: usize,
}

impl Shelf {
    pub(crate) fn new(folder: PathBuf, limit: usize) -> Self {
        Self { folder, limit }
    }

    /// Delete files nobody has needed for a week.
    pub(crate) fn sweep(&self) {
        let Ok(files) = fs::read_dir(&self.folder) else { return };
        for file in files.flatten() {
            let old = file
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|time| SystemTime::now().duration_since(time).is_ok_and(|age| age > KEEP_FILES));
            if old {
                // Tried again next time.
                fs::remove_file(file.path()).ok();
            }
        }
    }

    /// Everything the tool answered, in reading order, whether it is an error, and for the screen where the whole of
    /// it is when it was cut.
    pub(crate) fn result(
        &self,
        id: &str,
        result: CallToolResult,
        limit: Option<usize>,
    ) -> (Vec<ToolContent>, bool, Option<Value>) {
        let mut page = Page::new(self, id);
        // The same data comes twice from most servers: as text and as JSON.
        if result.content.is_empty()
            && let Some(data) = &result.structured_content
        {
            page.text(&data.to_string());
        }
        for block in result.content {
            match block {
                ContentBlock::Text(text) => page.text(&text.text),
                ContentBlock::Image(image) => page.picture(&image.mime_type, image.data),
                ContentBlock::Audio(audio) => page.file(&audio.mime_type, &audio.data),
                ContentBlock::Resource(embedded) => page.resource(embedded.resource),
                ContentBlock::ResourceLink(link) => {
                    page.text(&format!(
                        "[resource {} ({})]",
                        one_line(&link.uri, 500),
                        one_line(&link.name, 200)
                    ));
                }
                _ => page.text("[content of a kind we don't know]"),
            }
        }
        let (content, display) = page.finish(limit);
        (content, result.is_error.unwrap_or(false), display)
    }

    pub(crate) fn resource(&self, id: &str, contents: Vec<ResourceContents>) -> Vec<ToolContent> {
        let mut page = Page::new(self, id);
        for resource in contents {
            page.resource(resource);
        }
        page.finish(None).0
    }

    pub(crate) fn block(&self, id: &str, block: ContentBlock) -> Vec<ToolContent> {
        self.result(id, CallToolResult::success(vec![block]), None).0
    }

    fn save(&self, id: &str, kind: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.folder)?;
        let id: String = id.chars().filter(char::is_ascii_alphanumeric).take(40).collect();
        for number in 0..1000 {
            let path = self.folder.join(format!("{id}-{number}.{kind}"));
            match create_private(&path) {
                Ok(mut file) => {
                    io::Write::write_all(&mut file, bytes)?;
                    return Ok(path);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

/// A new file that only this person can read. Fails when there is one already.
pub(crate) fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

struct Page<'a> {
    shelf: &'a Shelf,
    id: &'a str,
    text: String,
    pictures: Vec<ToolContent>,
}

impl<'a> Page<'a> {
    fn new(shelf: &'a Shelf, id: &'a str) -> Self {
        Self { shelf, id, text: String::new(), pictures: Vec::new() }
    }

    fn text(&mut self, text: &str) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(&clean(text));
    }

    fn picture(&mut self, kind: &str, data: String) {
        let known = PICTURES.contains(&kind);
        if known
            && data.len() / 4 * 3 <= MAX_PICTURE
            && self.pictures.len() < MAX_PICTURES
            && looks_like(kind, &data)
        {
            self.pictures.push(ToolContent::Image { media_type: kind.to_owned(), data });
        } else {
            self.file(kind, &data);
        }
    }

    fn file(&mut self, kind: &str, data: &str) {
        let shown = one_line(kind, 100);
        let ending = kind.rsplit(['/', '+']).next().unwrap_or_default();
        let ending: String = ending.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
        let ending = if ending.is_empty() { "bin" } else { &ending };
        let note = match STANDARD.decode(data) {
            Err(_) => format!("[{shown} that can't be read: it is not Base64]"),
            Ok(bytes) => match self.shelf.save(self.id, ending, &bytes) {
                Ok(path) => format!("[{shown}, {} bytes, saved as {}]", bytes.len(), path.display()),
                Err(error) => format!("[{shown}, {} bytes, which could not be saved: {error}]", bytes.len()),
            },
        };
        self.text(&note);
    }

    fn resource(&mut self, resource: ResourceContents) {
        match resource {
            ResourceContents::TextResourceContents { uri, text, .. } => {
                self.text(&format!("[{}]", one_line(&uri, 500)));
                self.text(&text);
            }
            ResourceContents::BlobResourceContents { uri, mime_type, blob, .. } => {
                self.text(&format!("[{}]", one_line(&uri, 500)));
                self.picture(mime_type.as_deref().unwrap_or("application/octet-stream"), blob);
            }
            _ => self.text("[a resource of a kind we don't know]"),
        }
    }

    fn finish(self, limit: Option<usize>) -> (Vec<ToolContent>, Option<Value>) {
        let limit = limit.unwrap_or(0).clamp(self.shelf.limit, MOST_CHARACTERS.max(self.shelf.limit));
        let length = self.text.chars().count();
        let (mut content, mut display) = (Vec::new(), None);
        if length > limit {
            let place = match self.shelf.save(self.id, "txt", self.text.as_bytes()) {
                Ok(path) => {
                    let saved = json!({"bytes": self.text.len(), "all": true});
                    display = Some(json!({"file": path, "saved": saved}));
                    format!("The whole result is in {}", path.display())
                }
                Err(error) => format!("The whole result could not be saved ({error})"),
            };
            let end: String = self.text.chars().skip(length - limit / 5).collect();
            let start = shortened(&self.text, limit / 5 * 4);
            let missing = length - limit / 5 * 5;
            content.push(ToolContent::Text {
                text: format!("{start}\n\n[{missing} characters left out. {place}]\n\n{end}"),
            });
        } else if !self.text.trim().is_empty() {
            content.push(ToolContent::Text { text: self.text });
        }
        content.extend(self.pictures);
        if content.is_empty() {
            content.push(ToolContent::Text { text: "(no output)".into() });
        }
        (content, display)
    }
}

/// Providers refuse a whole request when a picture isn't what it says it is.
fn looks_like(kind: &str, data: &str) -> bool {
    let start = match data.get(..16).map(|start| STANDARD.decode(start)) {
        Some(Ok(start)) => start,
        _ => return false,
    };
    match kind {
        "image/png" => start.starts_with(b"\x89PNG"),
        "image/jpeg" => start.starts_with(b"\xff\xd8\xff"),
        "image/gif" => start.starts_with(b"GIF8"),
        _ => start.starts_with(b"RIFF"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn shelf(limit: usize) -> (tempfile::TempDir, Shelf) {
        let folder = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(folder.path().join("results"), limit);
        (folder, shelf)
    }

    fn read(shelf: &Shelf, result: serde_json::Value, limit: Option<usize>) -> Vec<ToolContent> {
        shelf.result("call/../1", serde_json::from_value(result).unwrap(), limit).0
    }

    fn text(content: &ToolContent) -> &str {
        match content {
            ToolContent::Text { text } => text,
            ToolContent::Image { .. } => panic!("a picture"),
        }
    }

    /// MODEL-132
    #[test]
    fn an_empty_result_says_so_and_data_alone_is_shown() {
        let (_folder, shelf) = shelf(100);
        assert_eq!(text(&read(&shelf, json!({"content": []}), None)[0]), "(no output)");
        assert_eq!(
            text(&read(&shelf, json!({"content": [], "structuredContent": {"a": 1}}), None)[0]),
            r#"{"a":1}"#
        );
        let both =
            json!({"content": [{"type": "text", "text": "a\u{1b}[31m"}], "structuredContent": {"a": 1}});
        assert_eq!(text(&read(&shelf, both, None)[0]), "a");
    }

    /// CC-805, SAFE-186
    #[test]
    fn a_long_result_is_cut_in_the_middle_and_saved_whole() {
        let (folder, shelf) = shelf(100);
        let long = format!("start{}end", "é".repeat(1000));
        let result = json!({"content": [{"type": "text", "text": long}]});
        let content = read(&shelf, result.clone(), None);
        let shown = text(&content[0]);
        assert!(shown.starts_with("starté") && shown.ends_with("éend"), "{shown}");
        assert!(shown.contains("908 characters left out"), "{shown}");
        let files: Vec<_> =
            fs::read_dir(folder.path().join("results")).unwrap().map(|file| file.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        assert!(shown.contains(files[0].to_str().unwrap()));
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), long);
        assert_eq!(text(&read(&shelf, result, Some(2000))[0]), long);
    }

    /// CC-806
    #[test]
    fn a_picture_is_passed_on_and_anything_else_becomes_a_file() {
        let (_folder, shelf) = shelf(1000);
        let png = STANDARD.encode(b"\x89PNG\r\n\x1a\n and more");
        let result = json!({"content": [
            {"type": "image", "mimeType": "image/png", "data": png},
            {"type": "image", "mimeType": "image/png", "data": STANDARD.encode("<svg>not a png</svg>")},
            {"type": "audio", "mimeType": "audio/wav", "data": "%%"},
            {"type": "resource", "resource": {"uri": "file:///etc/passwd", "text": "root"}},
            {"type": "resource_link", "uri": "docs://a", "name": "A"}
        ]});
        let content = read(&shelf, result, None);
        assert_eq!(content.len(), 2);
        let shown = text(&content[0]);
        assert!(shown.contains("[image/png, 20 bytes, saved as "), "{shown}");
        assert!(shown.contains("[audio/wav that can't be read: it is not Base64]"), "{shown}");
        assert!(shown.contains("[file:///etc/passwd]\nroot\n[resource docs://a (A)]"), "{shown}");
        assert_eq!(content[1], ToolContent::Image { media_type: "image/png".into(), data: png });
    }
}
