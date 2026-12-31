//! `Edit`: replace text in one file, all of it or nothing.

use std::{path::Path, sync::Arc};

use blinkcode_api::{FileChange, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    diff::Diff,
    errors::{self, Changed},
    matching::{self, Miss},
    open::{self, Encoding, Kind},
};
use crate::{
    EditForm, Wording,
    args::{parse, refusal},
    tool::{Form, Shared, from_spec, quiet, shown, spec},
};

const LARGEST: u64 = 100 * 1024 * 1024;
const SHORT_DIFF: usize = 4_000;

pub struct Edit {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    file_path: String,
    old_string: Option<String>,
    new_string: Option<String>,
    #[serde(default)]
    replace_all: bool,
    #[serde(default)]
    edits: Vec<Replace>,
}

#[derive(Deserialize)]
struct Replace {
    old_string: String,
    new_string: String,
    #[serde(default)]
    replace_all: bool,
}

#[derive(Deserialize)]
struct AnchorArgs {
    file_path: String,
    edits: Vec<AnchorEdit>,
}

#[derive(Deserialize)]
struct AnchorEdit {
    from: Option<String>,
    to: Option<String>,
    after: Option<String>,
    text: String,
}

impl Edit {
    pub fn new(shared: Arc<Shared>) -> Self {
        let spec = match shared.options.edit_form {
            EditForm::Replace | EditForm::Patch => replace_spec(shared.options.wording),
            EditForm::Anchors => anchor_spec(),
        };
        Self { spec, shared }
    }
}

fn replace_spec(wording: Wording) -> Form {
    if wording.only_lists {
        return list_spec();
    }
    let several = if wording.edit_list {
        "Make all changes to a file in one call with `edits`; they are made in order, all or none. For several \
         files put several calls into one answer."
    } else {
        "`edits` makes several changes in one step."
    };
    let text = json!({"type": "string"});
    let edit = json!({
        "type": "object",
        "properties": {"old_string": text, "new_string": text, "replace_all": quiet(json!({"type": "boolean"}))},
        "required": ["old_string", "new_string"],
    });
    spec(
        "Edit",
        &format!(
            "Replace text in a file. old_string is the exact text there now, with enough lines around it to \
             be unique. {several} The result shows the diff."
        ),
        json!({
            "file_path": text,
            "old_string": text,
            "new_string": text,
            "replace_all": {"type": "boolean"},
            "edits": {"type": "array", "items": edit},
        }),
        &["file_path"],
    )
}

/// The same tool, with one way to say it: a list of changes.
fn list_spec() -> Form {
    let text = json!({"type": "string"});
    let edit = json!({
        "type": "object",
        "properties": {"old_string": text, "new_string": text, "replace_all": quiet(json!({"type": "boolean"}))},
        "required": ["old_string", "new_string"],
    });
    spec(
        "Edit",
        "Change a file, all places at once. Each of `edits` replaces old_string, the exact text there now with \
         enough lines around it to be unique, by new_string. They are made in order, all or none. The result \
         shows the diff.",
        json!({
            "file_path": text,
            "edits": {"type": "array", "minItems": 1, "items": edit},
            "old_string": quiet(text.clone()),
            "new_string": quiet(text.clone()),
            "replace_all": quiet(json!({"type": "boolean"})),
        }),
        &["file_path"],
    )
}

fn anchor_spec() -> Form {
    let anchor = json!({"type": "string"});
    let edit = json!({
        "type": "object",
        "properties": {"from": anchor, "to": anchor, "after": anchor, "text": {"type": "string"}},
        "required": ["text"],
    });
    spec(
        "Edit",
        "Change lines of a file, named as Read shows them (`12:k3f`). Each edit puts `text` in the \
         place of the lines `from` to `to` (one line without `to`; empty text deletes them), or \
         inserts it behind `after` (`0` is the start). All edits of a call name the lines as they \
         are before it. The result shows the new names.",
        json!({"file_path": {"type": "string"}, "edits": {"type": "array", "minItems": 1, "items": edit}}),
        &["file_path", "edits"],
    )
}

#[async_trait::async_trait]
impl Tool for Edit {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let path = input["file_path"].as_str().unwrap_or_default();
        Ok(Access::Write { paths: vec![self.shared.ask_for(path, context)?] })
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "file_path")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let (shared, here) = (Arc::clone(&self.shared), context.clone());
        if self.shared.options.edit_form == EditForm::Anchors {
            let args: AnchorArgs = parse(&self.spec, input)?;
            let path = self.shared.claim(&args.file_path, &context)?;
            let done = crate::tool::blocking(move || {
                change(&shared, &path, &here, |_, text| Ok((by_anchor(text, &args.edits)?, Vec::new())))
            })
            .await?;
            return Ok(errors::after(&self.shared, &context, done).await);
        }
        let mut args: Args = parse(&self.spec, input)?;
        let edits = self.edits(&mut args)?;
        let path = self.shared.claim(&args.file_path, &context)?;
        let done = crate::tool::blocking(move || {
            if !path.exists() && edits.len() == 1 && edits[0].old_string.is_empty() {
                return super::write::write(&shared, &path, &edits[0].new_string, &here);
            }
            change(&shared, &path, &here, |name, text| by_text(name, text, &edits))
        })
        .await?;
        Ok(errors::after(&self.shared, &context, done).await)
    }
}

impl Edit {
    fn edits(&self, args: &mut Args) -> Result<Vec<Replace>, ToolError> {
        let mut edits = std::mem::take(&mut args.edits);
        match (args.old_string.take(), args.new_string.take()) {
            (Some(old), _) if old.is_empty() && !edits.is_empty() => {}
            (Some(old_string), Some(new_string)) => {
                edits.insert(0, Replace { old_string, new_string, replace_all: args.replace_all });
            }
            (None, None) if !edits.is_empty() => {}
            (Some(_), None) => return Err(refusal(&self.spec, &["`new_string` is missing".into()])),
            _ => return Err(refusal(&self.spec, &["`old_string` is missing".into()])),
        }
        Ok(edits)
    }
}

/// Read the file, let `edit` make the new text, and write it in one step.
fn change(
    shared: &Shared,
    path: &Path,
    context: &ToolContext,
    edit: impl FnOnce(&str, &str) -> Result<(String, Vec<&'static str>), ToolError>,
) -> Result<(ToolOutput, Option<Changed>), ToolError> {
    let name = shared.shown(path, context);
    let (encoding, before) = current(shared, path, &name, context)?;
    let (after, notes) = edit(&name, &before)?;
    if before == after {
        return Err(ToolError::Failed(format!(
            "{name} is unchanged: the new text is the same as the old one."
        )));
    }
    let content = Some(open::encode(&after, encoding));
    context.files.apply(&context.call_id, vec![FileChange { path: path.to_owned(), content }])?;
    let diff = Diff::of(&name, &before, &after);
    let notes = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join(", ")) };
    let shown = match shared.options.edit_form {
        EditForm::Replace | EditForm::Patch => diff.short(SHORT_DIFF),
        EditForm::Anchors => with_anchors(&before, &after),
    };
    let text = format!("Edited {name}, {}{notes}\n{shown}", diff.counts());
    let output = ToolOutput { display: Some(diff.display()), ..ToolOutput::text(text) };
    Ok((output, Some(Changed { path: path.to_owned(), before: Some(before), after, is_moved: false })))
}

/// The text that is in a file now, if it can be written back byte for byte.
pub fn current(
    shared: &Shared,
    path: &Path,
    name: &str,
    context: &ToolContext,
) -> Result<(Encoding, String), ToolError> {
    let opened = open::open(path).map_err(|error| open::failed(shared, path, context, &error))?;
    let encoding = match opened.kind {
        Kind::Text(encoding) => encoding,
        Kind::Image => {
            return Err(ToolError::Failed(format!("{name} is a picture and can't be edited as text.")));
        }
        Kind::Pdf => return Err(ToolError::Failed(format!("{name} is a PDF and can't be edited as text."))),
        Kind::Binary(what, _) => {
            return Err(ToolError::Failed(format!("{name} is {what} and can't be edited as text.")));
        }
    };
    if opened.size > LARGEST {
        let size = crate::tool::size(opened.size);
        return Err(ToolError::Failed(format!(
            "{name} is too large to edit ({size}). Use a command such as `sed`."
        )));
    }
    open::writable(path, name)?;
    let bytes = context.files.read(path)?;
    let text = open::decode(&bytes, encoding).ok_or_else(|| {
        ToolError::Failed(format!(
            "{name} is not UTF-8 text, and an edit would damage its other characters. It was not \
             changed. Change it with a command that knows its encoding."
        ))
    })?;
    Ok((encoding, text))
}

fn by_text(name: &str, text: &str, edits: &[Replace]) -> Result<(String, Vec<&'static str>), ToolError> {
    let mut text = text.to_owned();
    let mut notes = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        let which =
            if edits.len() > 1 { format!("edit {} of {}: ", index + 1, edits.len()) } else { String::new() };
        let fail = |problem: String| Err(ToolError::Failed(format!("{which}{problem} Nothing was changed.")));
        if edit.old_string.is_empty() {
            if !text.is_empty() {
                return fail(format!(
                    "old_string is empty, but {name} is not. Name the text to replace, or use Write."
                ));
            }
            edit.new_string.clone_into(&mut text);
            continue;
        }
        if edit.old_string == edit.new_string {
            return fail("old_string and new_string are the same.".into());
        }
        match matching::find(&text, &edit.old_string, &edit.new_string, edit.replace_all) {
            Ok(found) => {
                notes.extend(found.note.filter(|note| !notes.contains(note)));
                for (range, new) in found.places.iter().rev() {
                    text.replace_range(range.clone(), new);
                }
            }
            Err(Miss::Several(lines)) => {
                let count = lines.len();
                let lines: Vec<String> = lines.iter().take(10).map(usize::to_string).collect();
                return fail(format!(
                    "old_string is in {name} {count} times, at lines {}. Add lines around it until it fits \
                     only one place, or set replace_all.",
                    lines.join(", ")
                ));
            }
            Err(Miss::Nowhere) => return fail(nowhere(name, &text, edit)),
        }
    }
    Ok((text, notes))
}

fn nowhere(name: &str, text: &str, edit: &Replace) -> String {
    let mut problem = format!("old_string is not in {name}.");
    if edit.new_string.trim().len() > 3
        && let Some(at) = text.find(edit.new_string.trim())
    {
        let line = matching::line_at(text, at);
        problem
            .push_str(&format!(" new_string is already there, at line {line}: was this edit made before?"));
    } else if let Some(range) = matching::closest(text, &edit.old_string) {
        let lines: Vec<String> = text
            .lines()
            .enumerate()
            .skip(range.start)
            .take(range.len())
            .map(|(index, line)| format!("{}\t{}", index + 1, &line[..crate::tool::floor(line, 500)]))
            .collect();
        problem.push_str(&format!(" The closest text is:\n{}\n", lines.join("\n")));
    } else {
        problem.push_str(" Nothing there looks like it. Read the file, or search for the place with Grep.");
    }
    problem
}

/// `12:k3f`: a line by its number, and by a check that it is still the same line.
///
/// `start` is the line without its end, or as much of it as [`super::read`] keeps.
pub fn anchor(number: u64, start: &[u8], length: u64) -> String {
    const LETTERS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    const START: usize = 8_000;
    let whole = start.len() as u64 == length;
    let (start, length) = match start.strip_suffix(b"\r") {
        Some(start) if whole => (start, length - 1),
        _ => (start, length),
    };
    let start = &start[..start.len().min(START)];
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ length;
    for byte in start {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let letter = |shift: u32| char::from(LETTERS[(hash >> shift) as usize & 31]);
    format!("{number}:{}{}{}", letter(20), letter(35), letter(50))
}

fn by_anchor(text: &str, edits: &[AnchorEdit]) -> Result<String, ToolError> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let line_end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut problems = Vec::new();
    // Each change takes the lines before `end` away from `start` on.
    let mut changes: Vec<(usize, usize, String)> = Vec::new();
    for edit in edits {
        let place = match (&edit.after, &edit.from) {
            (Some(after), None) => line(after, &lines, true).map(|at| (at, at)),
            (None, Some(from)) => line(from, &lines, false).and_then(|from| {
                let to = edit.to.as_ref().map_or(Ok(from), |to| line(to, &lines, false))?;
                if to < from { Err("`to` is above `from`".to_owned()) } else { Ok((from - 1, to)) }
            }),
            _ => Err("each edit needs either `from` or `after`".to_owned()),
        };
        match place {
            Ok((start, end)) => {
                let text = edit.text.strip_suffix('\n').unwrap_or(&edit.text);
                let mut text = text.replace("\r\n", "\n").replace('\n', line_end);
                if !edit.text.is_empty() {
                    text.push_str(line_end);
                }
                changes.push((start, end, text));
            }
            Err(problem) => problems.push(problem),
        }
    }
    changes.sort_by_key(|(start, end, _)| (*start, *end));
    if changes.windows(2).any(|pair| pair[1].0 < pair[0].1) {
        problems.push("two edits name the same lines".to_owned());
    }
    if !problems.is_empty() {
        return Err(ToolError::Failed(format!("{}. Nothing was changed.", problems.join("; "))));
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, new) in changes {
        out.extend(lines[at..start].iter().copied());
        if !out.is_empty() && !out.ends_with('\n') && !new.is_empty() {
            out.push_str(line_end);
        }
        out.push_str(&new);
        at = end;
    }
    out.extend(lines[at..].iter().copied());
    if !text.ends_with('\n') && !text.is_empty() && at == lines.len() {
        out.truncate(out.trim_end_matches(['\r', '\n']).len());
    }
    Ok(out)
}

/// The number of the line an anchor names, if the line is still what it was.
fn line(given: &str, lines: &[&str], may_be_zero: bool) -> Result<usize, String> {
    let wanted = given.split('|').next().unwrap_or_default().trim();
    let number = wanted.split(':').next().unwrap_or_default().trim().parse::<usize>();
    let Ok(number) = number else { return Err(format!("`{given}` is not a line name like `12:k3f`")) };
    if number == 0 && may_be_zero {
        return Ok(0);
    }
    if number == 0 || number > lines.len() {
        return Err(format!("there is no line {number}; the file has {}", lines.len()));
    }
    if named(number, lines[number - 1]) == wanted {
        return Ok(number);
    }
    let from = number.saturating_sub(3);
    let near: Vec<String> = lines[from..(number + 2).min(lines.len())]
        .iter()
        .zip(from + 1..)
        .map(|(line, number)| format!("{}|{}", named(number, line), line.trim_end_matches(['\r', '\n'])))
        .collect();
    Err(format!("line `{wanted}` has changed. It is now:\n{}\n", near.join("\n")))
}

fn named(number: usize, line: &str) -> String {
    let line = line.strip_suffix('\n').unwrap_or(line);
    anchor(number as u64, line.as_bytes(), line.len() as u64)
}

/// The changed part with its new names, so that the next edit needs no read.
pub fn with_anchors(before: &str, after: &str) -> String {
    let (old, new): (Vec<&str>, Vec<&str>) =
        (before.split_inclusive('\n').collect(), after.split_inclusive('\n').collect());
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let rest = old.len().min(new.len()) - same;
    let same_end = old.iter().rev().zip(new.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    let (from, until) = (same.saturating_sub(2), (new.len() - same_end + 2).min(new.len()));
    let mut out = String::new();
    for (index, line) in new[from..until].iter().enumerate() {
        if out.len() > SHORT_DIFF {
            out.push_str(&format!("[… to line {until}; read them for their names]\n"));
            break;
        }
        let shown = line.trim_end_matches(['\r', '\n']);
        let shown = &shown[..crate::tool::floor(shown, 500)];
        out.push_str(&format!("{}|{shown}\n", named(from + index + 1, line)));
    }
    if new.len() != old.len() {
        let moved = new.len() as i64 - old.len() as i64;
        out.push_str(&format!("[every line below has moved by {moved:+}]\n"));
    }
    out
}
