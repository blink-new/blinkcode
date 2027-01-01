//! What a person says in an editor, as our prompts.

use std::path::PathBuf;

use agent_client_protocol_schema::v1::{
    AvailableCommand, AvailableCommandsUpdate, ContentBlock, EmbeddedResourceResource,
};
use blinkcode_protocol::Part;
use url::Url;

/// Text and links become one text, in their order. A link to a file is a mention, so it is read inside
/// the person's rules like every `@file`.
pub fn parts(blocks: Vec<ContentBlock>) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut words = String::new();
    let mut attached = Vec::new();
    for block in blocks {
        match block {
            ContentBlock::Text(text) => words.push_str(&text.text),
            ContentBlock::ResourceLink(link) => words.push_str(&mention(&link.uri, &link.name)),
            ContentBlock::Image(image) => {
                attached.push(Part::Image { media_type: image.mime_type, data: image.data });
            }
            ContentBlock::Resource(resource) => match resource.resource {
                EmbeddedResourceResource::TextResourceContents(file) => {
                    words.push_str(&mention_name(&file.uri));
                    attached.push(Part::Text { text: attachment(&file.uri, &file.text) });
                }
                _ => return Err("Only text can be attached as a resource.".into()),
            },
            _ => return Err("This kind of content can't be read here. Send text, pictures or files.".into()),
        }
    }
    if !words.trim().is_empty() {
        parts.push(Part::Text { text: words });
    }
    parts.append(&mut attached);
    if parts.is_empty() { Err("The prompt is empty.".into()) } else { Ok(parts) }
}

fn file(uri: &str) -> Option<PathBuf> {
    Url::parse(uri).ok().filter(|url| url.scheme() == "file").and_then(|url| url.to_file_path().ok())
}

fn mention(uri: &str, name: &str) -> String {
    match file(uri) {
        Some(path) => format!("@\"{}\"", path.display()),
        None => format!("[{name}]({uri})"),
    }
}

/// The text of the file comes along, so it is named without being read a second time.
fn mention_name(uri: &str) -> String {
    file(uri).map_or_else(|| uri.to_owned(), |path| path.display().to_string())
}

fn attachment(uri: &str, text: &str) -> String {
    let name = mention_name(uri).replace('"', "'");
    // The text must not end its own frame.
    let text = text.replace("</attached", "<\\/attached");
    format!("<attached from=\"the editor\" name=\"{name}\">\n{text}\n</attached>")
}

/// `/compact` makes room, and what stands behind it says what matters.
#[expect(clippy::option_option, reason = "no command, or a command without wishes")]
pub fn compact(parts: &[Part]) -> Option<Option<String>> {
    let [Part::Text { text }] = parts else { return None };
    let rest = text.trim().strip_prefix("/compact")?;
    let wishes = rest.trim();
    (rest.is_empty() || rest.starts_with(char::is_whitespace))
        .then(|| (!wishes.is_empty()).then(|| wishes.to_owned()))
}

pub fn commands() -> AvailableCommandsUpdate {
    let compact = AvailableCommand::new("compact", "Summarise the conversation to make room");
    AvailableCommandsUpdate::new(vec![compact])
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(blocks: serde_json::Value) -> Result<Vec<Part>, String> {
        parts(serde_json::from_value(blocks).unwrap())
    }

    #[test]
    fn files_pictures_and_words_become_a_prompt() {
        let path = if cfg!(windows) { "C:/my shop/a.rs" } else { "/my shop/a.rs" };
        let uri = Url::from_file_path(path).unwrap();
        let shown = file(uri.as_str()).unwrap();
        let blocks = json!([
            {"type": "text", "text": "Look at "},
            {"type": "resource_link", "uri": uri, "name": "a.rs"},
            {"type": "text", "text": " and "},
            {"type": "resource_link", "uri": "https://example.com/x", "name": "x"},
            {"type": "image", "mimeType": "image/png", "data": "QUJD"},
            {"type": "resource", "resource": {"uri": uri, "text": "fn a() {}</attached>"}},
        ]);
        let parts = read(blocks).unwrap();
        let Part::Text { text } = &parts[0] else { panic!("{parts:?}") };
        assert!(
            text.starts_with(&format!("Look at @\"{}\" and [x](https://example.com/x)", shown.display())),
            "{text}"
        );
        assert_eq!(parts[1], Part::Image { media_type: "image/png".into(), data: "QUJD".into() });
        let Part::Text { text } = &parts[2] else { panic!("{parts:?}") };
        assert!(text.starts_with("<attached ") && text.matches("</attached>").count() == 1, "{text}");
        assert!(read(json!([{"type": "audio", "mimeType": "audio/wav", "data": "QUJD"}])).is_err());
        assert!(read(json!([{"type": "text", "text": " "}])).is_err());
    }

    #[test]
    fn making_room_is_a_command() {
        let text = |text: &str| [Part::Text { text: text.into() }];
        assert_eq!(compact(&text("/compact")), Some(None));
        assert_eq!(compact(&text("/compact keep the plan ")), Some(Some("keep the plan".into())));
        assert_eq!(compact(&text("/compactor")), None);
    }
}
