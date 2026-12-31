//! `Write`: a whole file.

use std::sync::Arc;

use blinkcode_api::{FileChange, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{Access, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    diff::Diff,
    errors::{self, Changed},
    open::{self, Encoding, Kind},
};
use crate::place::Place;
use crate::{
    args::parse,
    tool::{Form, Shared, shown, spec},
};

const SHORT_DIFF: usize = 2_000;
/// Beyond this the old content isn't compared.
const COMPARE: u64 = 20 * 1024 * 1024;

pub struct Write {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    file_path: String,
    content: String,
}

impl Write {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            spec: spec(
                "Write",
                "Create or replace a file. Read an existing one first.",
                json!({"file_path": {"type": "string"}, "content": {"type": "string"}}),
                &["file_path", "content"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for Write {
    fn spec(&self) -> &ToolSpec {
        self.spec.sent()
    }

    fn prepare(&self, mut input: Value) -> Result<Value, ToolError> {
        // For a JSON file some models send the JSON itself instead of its text.
        if let content @ (Value::Object(_) | Value::Array(_)) = &mut input["content"] {
            let text = serde_json::to_string_pretty(content).unwrap_or_default();
            *content = Value::String(text + "\n");
        }
        crate::args::prepare(&self.spec, input)
    }

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let path = input["file_path"].as_str().unwrap_or_default();
        Ok(Access::Write { paths: vec![self.shared.ask_for(path, context)?] })
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "file_path")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let path = self.shared.claim(&args.file_path, &context)?;
        let shared = Arc::clone(&self.shared);
        let here = context.clone();
        let done = crate::tool::blocking(move || write(&shared, &path, &args.content, &here)).await?;
        Ok(errors::after(&self.shared, &context, done).await)
    }
}

/// The second part is absent when nothing had to change.
pub fn write(
    shared: &Shared,
    path: &Place,
    content: &str,
    context: &ToolContext,
) -> Result<(ToolOutput, Option<Changed>), ToolError> {
    let name = shared.shown(path, context);
    if path.is_dir() {
        return Err(ToolError::Failed(format!("{name} is a folder.")));
    }
    let before = match open::open(path) {
        Ok(opened) => Some(opened),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(open::failed(shared, path, context, &error)),
    };
    let is_new = before.is_none();
    open::writable(path, &name)?;
    let mut encoding = Encoding::Utf8;
    let mut old = String::new();
    if let Some(opened) = before
        && let Kind::Text(found) = opened.kind
        && opened.size <= COMPARE
        && let Some(text) = open::read_all(opened).ok().and_then(|bytes| open::decode(&bytes, found))
    {
        (encoding, old) = (found, text);
    }
    // A model writes `\n`. A file that had Windows line ends keeps them.
    let is_crlf = old.contains("\r\n") && !old.replace("\r\n", "").contains('\n');
    let content =
        if is_crlf { content.replace("\r\n", "\n").replace('\n', "\r\n") } else { content.to_owned() };
    if !is_new && old == content && !(old.is_empty() && path.metadata().is_ok_and(|about| about.len() > 0)) {
        return Ok((ToolOutput::text(format!("{name} already has exactly this content.")), None));
    }
    let bytes = open::encode(&content, encoding);
    context
        .files
        .apply(&context.call_id, vec![FileChange { path: path.real().to_owned(), content: Some(bytes) }])?;
    let diff = Diff::of(&name, &old, &content);
    let text = if is_new {
        format!("Created {name}, {} lines.", content.lines().count())
    } else {
        format!("Wrote {name}, {}\n{}", diff.counts(), diff.short(SHORT_DIFF))
    };
    let output = ToolOutput { display: Some(diff.display()), ..ToolOutput::text(text) };
    Ok((
        output,
        Some(Changed {
            path: path.to_path_buf(),
            before: (!is_new).then_some(old),
            after: content,
            is_moved: false,
        }),
    ))
}
