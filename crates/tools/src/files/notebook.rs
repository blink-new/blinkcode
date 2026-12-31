//! Notebooks: cells with their outputs to read, and one cell at a time to change.

use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use blinkcode_api::{FileChange, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{Access, ToolContent};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{image, open};
use crate::{
    args::parse,
    tool::{Form, Shared, floor, from_spec, shown, spec},
};

const OUTPUT: usize = 4_000;
const TEXT: usize = 60_000;
const PICTURES: usize = 5;

/// `None` when the file is not a notebook after all; it is then read as text.
pub fn show(name: &str, bytes: &[u8], side: u32) -> Option<ToolOutput> {
    let notebook: Value = serde_json::from_slice(bytes).ok()?;
    let cells = notebook["cells"].as_array()?;
    let language = notebook["metadata"]["kernelspec"]["language"].as_str().unwrap_or("unknown language");
    let mut text = format!("{name}: notebook, {language}, {} cells\n", cells.len());
    let mut pictures = Vec::new();
    for (index, cell) in cells.iter().enumerate() {
        if text.len() > TEXT {
            text.push_str(&format!(
                "\n[… {} more cells; read on with offset=1 as plain JSON]\n",
                cells.len() - index
            ));
            break;
        }
        let kind = cell["cell_type"].as_str().unwrap_or("raw");
        text.push_str(&format!("\n--- cell {} ({kind}) ---\n{}\n", id(cell, index), joined(&cell["source"])));
        for output in cell["outputs"].as_array().into_iter().flatten() {
            let (said, picture) = said(output);
            if !said.trim().is_empty() {
                let cut = floor(&said, OUTPUT);
                let more = if cut < said.len() { "\n[… cut]" } else { "" };
                text.push_str(&format!("output:\n{}{more}\n", said[..cut].trim_end()));
            }
            if pictures.len() < PICTURES
                && let Some(picture) = picture.and_then(|bytes| image::prepare(&bytes, side).ok())
            {
                text.push_str(&format!("output: picture {}\n", pictures.len() + 1));
                pictures.push(picture.content());
            }
        }
    }
    let content = std::iter::once(ToolContent::Text { text }).chain(pictures).collect();
    Some(ToolOutput { content, ..ToolOutput::default() })
}

fn id(cell: &Value, index: usize) -> String {
    cell["id"].as_str().map_or_else(|| format!("cell-{index}"), str::to_owned)
}

/// Notebooks keep a text as one string or as a list of lines.
fn joined(text: &Value) -> String {
    match text {
        Value::String(text) => text.clone(),
        Value::Array(lines) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

fn said(output: &Value) -> (String, Option<Vec<u8>>) {
    if output["output_type"] == "error" {
        let (name, value) = (joined(&output["ename"]), joined(&output["evalue"]));
        return (format!("{name}: {value}"), None);
    }
    if output["output_type"] == "stream" {
        return (joined(&output["text"]), None);
    }
    let data = &output["data"];
    let picture = ["image/png", "image/jpeg"].iter().find_map(|kind| {
        let text: String = joined(&data[*kind]).split_whitespace().collect();
        STANDARD.decode(text).ok().filter(|bytes| !bytes.is_empty())
    });
    (if picture.is_some() { String::new() } else { joined(&data["text/plain"]) }, picture)
}

pub struct NotebookEdit {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    file_path: String,
    cell_id: Option<String>,
    #[serde(default)]
    new_source: String,
    cell_type: Option<String>,
    edit_mode: Option<String>,
}

impl NotebookEdit {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            spec: spec(
                "NotebookEdit",
                "Change one cell of a Jupyter notebook. `insert` puts a new cell behind cell_id, or first \
                 without one.",
                json!({
                    "file_path": {"type": "string"},
                    "cell_id": {"type": "string"},
                    "new_source": {"type": "string"},
                    "cell_type": {"type": "string", "enum": ["code", "markdown"]},
                    "edit_mode": {"type": "string", "enum": ["replace", "insert", "delete"]},
                }),
                &["file_path"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for NotebookEdit {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let args: Args = parse(&self.spec, input.clone())?;
        Ok(Access::Write { paths: self.shared.ask_for(&args.file_path, context)? })
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "file_path")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let path = self.shared.claim(&args.file_path, &context)?;
        let shared = Arc::clone(&self.shared);
        crate::tool::blocking(move || {
            let name = shared.shown(&path, &context);
            let opened = open::open(&path).map_err(|error| open::failed(&shared, &path, &context, &error))?;
            open::writable(&path, &name)?;
            let before = context.files.read(path.real(), &opened.file)?;
            let mut notebook: Value = serde_json::from_slice(&before)
                .map_err(|error| ToolError::Failed(format!("{name} is not a notebook: {error}")))?;
            let done = change(&mut notebook, &args)?;
            // One space is how Jupyter writes them. Anything else would change every line.
            let mut after = Vec::new();
            let style = serde_json::ser::PrettyFormatter::with_indent(b" ");
            serde::Serialize::serialize(
                &notebook,
                &mut serde_json::Serializer::with_formatter(&mut after, style),
            )
            .map_err(|error| ToolError::Failed(error.to_string()))?;
            if before.ends_with(b"\n") {
                after.push(b'\n');
            }
            let diff = super::diff::Diff::of(
                &name,
                &String::from_utf8_lossy(&before),
                &String::from_utf8_lossy(&after),
            );
            context.files.apply(
                &context.call_id,
                vec![FileChange { path: path.real().to_owned(), content: Some(after) }],
            )?;
            Ok(ToolOutput { display: Some(diff.display()), ..ToolOutput::text(done) })
        })
        .await
    }
}

fn change(notebook: &mut Value, args: &Args) -> Result<String, ToolError> {
    let minor = notebook["nbformat_minor"].as_u64().unwrap_or(0);
    let has_ids = minor >= 5 || notebook["nbformat"].as_u64().unwrap_or(4) > 4;
    let Some(cells) = notebook["cells"].as_array_mut() else {
        return Err(ToolError::Failed("This notebook is missing its list of cells".into()));
    };
    let ids: Vec<String> = cells.iter().enumerate().map(|(index, cell)| id(cell, index)).collect();
    let place = match &args.cell_id {
        Some(wanted) => Some(ids.iter().position(|id| id == wanted).ok_or_else(|| {
            ToolError::Failed(format!("No cell named `{wanted}`. Available cells: {}.", ids.join(", ")))
        })?),
        None => None,
    };
    let lines: Value = args.new_source.split_inclusive('\n').collect();
    match (args.edit_mode.as_deref().unwrap_or("replace"), place) {
        ("insert", place) => {
            let kind = args.cell_type.as_deref().unwrap_or("code");
            let mut cell = json!({"cell_type": kind, "metadata": {}, "source": lines});
            if kind == "code" {
                cell["execution_count"] = Value::Null;
                cell["outputs"] = json!([]);
            }
            let at = place.map_or(0, |index| index + 1);
            let mut id = format!("cell-{at}");
            if has_ids {
                id = (0..).map(|n| format!("new-{n}")).find(|id| !ids.contains(id)).unwrap_or_default();
                cell["id"] = json!(id);
            }
            cells.insert(at, cell);
            Ok(format!("Inserted cell {id} at place {}.", at + 1))
        }
        (_, None) => {
            Err(ToolError::Failed(format!("`cell_id` is missing. Available cells: {}.", ids.join(", "))))
        }
        ("delete", Some(index)) => {
            cells.remove(index);
            Ok(format!("Deleted cell {}.", ids[index]))
        }
        (_, Some(index)) => {
            let cell = &mut cells[index];
            cell["source"] = lines;
            if let Some(kind) = &args.cell_type {
                cell["cell_type"] = json!(kind);
            }
            let is_code = cell["cell_type"] == "code";
            // The old output belongs to the old source.
            if is_code {
                cell["execution_count"] = Value::Null;
                cell["outputs"] = json!([]);
            } else if let Some(fields) = cell.as_object_mut() {
                fields.shift_remove("outputs");
                fields.shift_remove("execution_count");
            }
            Ok(format!("Changed cell {}.", ids[index]))
        }
    }
}
