//! `Read`: text by line, pictures, PDFs by page, notebooks, folders.

use std::{
    io::{BufReader, Cursor, Read as _},
    path::Path,
    sync::Arc,
};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    image, notebook,
    open::{self, Encoding, Kind, Opened},
    pdf,
};
use crate::{
    EditForm,
    args::parse,
    tool::{Form, Shared, floor, from_spec, shown, spec},
};

const LINES: u64 = 2_000;
/// Bytes of one answer. More costs money and gains nothing measurable.
const PAGE: usize = 60_000;
/// Characters of one line. Longer ones are data or minified code.
const LINE: usize = 2_000;
/// Up to here a file is read whole and can be edited afterwards.
const WHOLE: u64 = 10 * 1024 * 1024;
const LARGEST_PICTURE: u64 = 128 * 1024 * 1024;
const FOLDER_ENTRIES: usize = 500;

pub struct Read {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    file_path: String,
    offset: Option<i64>,
    limit: Option<u64>,
    pages: Option<String>,
}

impl Read {
    pub fn new(shared: Arc<Shared>) -> Self {
        let lines = match shared.options.edit_form {
            EditForm::Replace | EditForm::Patch => "Lines come as `number<tab>text`.",
            EditForm::Anchors => "Lines come as `number:check|text`; Edit names them as `number:check`.",
        };
        let amount = if shared.options.wording.larger_reads {
            " One call gives up to 2,000 lines, from line `offset` on, so read a file whole or one large part of it, \
             never in small pieces."
        } else {
            ""
        };
        Self {
            spec: spec(
                "Read",
                &format!("Read a file (text, picture, PDF, notebook) or list a folder. {lines}{amount}"),
                json!({
                    "file_path": {"type": "string"},
                    "offset": {"type": "integer"},
                    "limit": {"type": "integer", "minimum": 1},
                    "pages": {"type": "string"},
                }),
                &["file_path"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for Read {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let args: Args = parse(&self.spec, input.clone())?;
        Ok(Access::Read { paths: vec![self.shared.ask_for(&args.file_path, context)?] })
    }

    fn title(&self, input: &Value) -> String {
        let path = shown(input, "file_path");
        match (input["offset"].as_i64(), input["limit"].as_i64(), input["pages"].as_str()) {
            (_, _, Some(pages)) => format!("{path} pages {pages}"),
            (Some(from), Some(count), _) if from > 0 => {
                format!("{path} lines {from}-{}", from.saturating_add(count) - 1)
            }
            (Some(from), None, _) if from > 0 => format!("{path} from line {from}"),
            _ => path,
        }
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        true
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let path = self.shared.claim(&args.file_path, &context)?;
        let shared = Arc::clone(&self.shared);
        crate::tool::blocking(move || read(&shared, &path, &args, &context)).await
    }
}

fn read(shared: &Shared, path: &Path, args: &Args, context: &ToolContext) -> Result<ToolOutput, ToolError> {
    let name = shared.shown(path, context);
    if path.is_dir() {
        return folder(path, &name);
    }
    let opened = open::open(path).map_err(|error| open::failed(shared, path, context, &error))?;
    let io = |error: std::io::Error| ToolError::Failed(format!("{name}: {error}"));
    match opened.kind {
        Kind::Image if opened.size > LARGEST_PICTURE => Err(too_large(&name, opened.size)),
        Kind::Image => {
            let picture = image::prepare(&open::read_all(opened).map_err(io)?, shared.options.image_side)
                .map_err(|problem| ToolError::Failed(format!("{name} {problem}")))?;
            Ok(picture.output(&name))
        }
        Kind::Pdf if opened.size > LARGEST_PICTURE => Err(too_large(&name, opened.size)),
        Kind::Pdf => pdf::read(&name, open::read_all(opened).map_err(io)?, args.pages.as_deref()),
        Kind::Binary(what, hint) => Err(ToolError::Failed(format!(
            "{name} is {what} ({}), not text. {hint}",
            crate::tool::size(opened.size)
        ))),
        Kind::Text(encoding) => text(shared, path, &name, opened, encoding, args, context),
    }
}

fn too_large(name: &str, size: u64) -> ToolError {
    ToolError::Failed(format!("{name} is too large to look at ({}).", crate::tool::size(size)))
}

fn text(
    shared: &Shared,
    path: &Path,
    name: &str,
    opened: Opened,
    encoding: Encoding,
    args: &Args,
    context: &ToolContext,
) -> Result<ToolOutput, ToolError> {
    let page = Page {
        offset: args.offset.unwrap_or(1),
        limit: args.limit.unwrap_or(LINES),
        anchors: shared.options.edit_form == EditForm::Anchors,
    };
    if opened.size > WHOLE {
        if !matches!(encoding, Encoding::Utf8 | Encoding::Utf8Mark) {
            return Err(too_large(name, opened.size));
        }
        let size = opened.size;
        let mut file = opened.file;
        let open = || {
            std::io::Seek::rewind(&mut file)?;
            Ok(BufReader::with_capacity(1 << 20, file.try_clone()?.take(size)))
        };
        return page.show(name, open, context);
    }
    // Through the journal, so that a later edit knows which version the agent has seen.
    let bytes = context.files.read(path)?;
    if path.extension().is_some_and(|extension| extension == "ipynb")
        && args.offset.is_none()
        && let Some(cells) = notebook::show(name, &bytes, shared.options.image_side)
    {
        return Ok(cells);
    }
    let bytes = match encoding {
        Encoding::Utf8 => bytes,
        _ => open::decode(&bytes, encoding).map(String::into_bytes).unwrap_or(bytes),
    };
    if bytes.is_empty() {
        return Ok(ToolOutput::text(format!("{name} is empty.")));
    }
    page.show(name, || Ok(Cursor::new(&bytes)), context)
}

struct Page {
    offset: i64,
    limit: u64,
    anchors: bool,
}

impl Page {
    fn show<R: std::io::Read>(
        &self,
        name: &str,
        mut open: impl FnMut() -> std::io::Result<R>,
        context: &ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        let io = |error: std::io::Error| ToolError::Failed(format!("{name}: {error}"));
        let first = if self.offset < 0 {
            let total = lines(open().map_err(io)?, context, |_, _, _| {})?;
            total.saturating_sub(self.offset.unsigned_abs()) + 1
        } else {
            self.offset.max(1).unsigned_abs()
        };
        let mut out = String::new();
        let mut last = 0;
        let mut full = false;
        let mut damaged = false;
        let total = lines(open().map_err(io)?, context, |number, start, length| {
            full |= number >= first.saturating_add(self.limit) || (number > first && out.len() >= PAGE);
            if number < first || full {
                return;
            }
            let line = String::from_utf8_lossy(start);
            let line = line.strip_suffix('\r').unwrap_or(&line);
            let shown = &line[..line.char_indices().nth(LINE).map_or(line.len(), |(at, _)| at)];
            damaged |= shown.contains('\u{fffd}') && std::str::from_utf8(start).is_err();
            if self.anchors {
                out.push_str(&format!("{}|{shown}", super::edit::anchor(number, start, length)));
            } else {
                out.push_str(&format!("{number}\t{shown}"));
            }
            if shown.len() < line.len() || length > start.len() as u64 {
                let more = length.saturating_sub(shown.len() as u64);
                out.push_str(&format!("[… {more} more bytes in this line]"));
            }
            out.push('\n');
            last = number;
        })?;
        if first > total {
            return Err(ToolError::Failed(format!(
                "{name} has only {total} lines; offset {first} is behind its end."
            )));
        }
        if last < total || first > 1 {
            out.push_str(&format!("[lines {first}-{last} of {total}"));
            out.push_str(&if last < total {
                format!("; go on with offset={}]\n", last + 1)
            } else {
                "]\n".to_owned()
            });
        }
        if damaged {
            out.push_str("[some bytes are not UTF-8 and show as \u{fffd}; change this file with a command, not with Edit]\n");
        }
        Ok(ToolOutput::text(out))
    }
}

/// Call `each` with the number, the start and the length of every line, and return how many
/// there are. A line of any length takes no more memory than its start.
fn lines(
    mut from: impl std::io::Read,
    context: &ToolContext,
    mut each: impl FnMut(u64, &[u8], u64),
) -> Result<u64, ToolError> {
    /// Enough for every character that is shown.
    const START: usize = LINE * 4 + 4;
    let mut buffer = vec![0; 256 * 1024];
    let (mut start, mut length, mut number) = (Vec::with_capacity(START), 0_u64, 0_u64);
    loop {
        if context.cancel.is_cancelled() {
            return Err(ToolError::Interrupted("the file was not read to its end".into()));
        }
        let read = from.read(&mut buffer).map_err(|error| ToolError::Failed(error.to_string()))?;
        if read == 0 {
            break;
        }
        let mut rest = &buffer[..read];
        while !rest.is_empty() {
            let end = memchr::memchr(b'\n', rest);
            let part = &rest[..end.unwrap_or(rest.len())];
            start.extend_from_slice(&part[..part.len().min(START - start.len())]);
            length += part.len() as u64;
            rest = &rest[(part.len() + usize::from(end.is_some())).min(rest.len())..];
            if end.is_some() {
                number += 1;
                each(number, &start, length);
                start.clear();
                length = 0;
            }
        }
    }
    if length > 0 {
        number += 1;
        each(number, &start, length);
    }
    Ok(number)
}

fn folder(path: &Path, name: &str) -> Result<ToolOutput, ToolError> {
    let entries = std::fs::read_dir(path).map_err(|error| ToolError::Failed(format!("{name}: {error}")))?;
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| {
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            let name = crate::paths::printable(&entry.file_name().to_string_lossy());
            if is_folder { format!("{name}/") } else { name }
        })
        .collect();
    names.sort_unstable();
    let count = names.len();
    names.truncate(FOLDER_ENTRIES);
    let mut text = format!("{name} is a folder with {count} entries:\n{}\n", names.join("\n"));
    if count > FOLDER_ENTRIES {
        text.push_str(&format!("[… {} more; use Glob]\n", count - FOLDER_ENTRIES));
    }
    text.truncate(floor(&text, PAGE));
    Ok(ToolOutput::text(text))
}
