//! `apply_patch`: several files in one text, all of them or none.
//!
//! The form is the public one of Codex CLI. Ours differs in two ways: nothing is written
//! before every part has found its place, and two possible places are an error.

use std::sync::Arc;

use blinkcode_api::{FileChange, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    diff::Diff,
    edit::current,
    errors::{self, Changed},
    matching::{self, Miss},
    open::{self, Encoding},
};
use crate::place::Place;
use crate::{
    args::parse,
    tool::{Form, Shared, from_spec, spec},
};

const SHORT_DIFF: usize = 4_000;

pub struct ApplyPatch {
    spec: Form,
    shared: Arc<Shared>,
    /// It may only change files that are there.
    only_edits: bool,
}

#[derive(Deserialize)]
struct Args {
    patch: String,
}

#[derive(Debug, PartialEq)]
struct Part<'a> {
    path: &'a str,
    action: Action<'a>,
}

#[derive(Debug, PartialEq)]
enum Action<'a> {
    Add(String),
    Delete,
    Update { to: Option<&'a str>, hunks: Vec<Hunk<'a>> },
}

#[derive(Debug, Default, PartialEq)]
struct Hunk<'a> {
    /// What stands behind `@@`: a line above the change, such as the head of its function.
    below: Vec<&'a str>,
    old: Vec<&'a str>,
    new: Vec<&'a str>,
    at_end: bool,
}

impl ApplyPatch {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            spec: spec(
                "apply_patch",
                "Change files with a patch:\n*** Begin Patch\n*** Update File: src/a.rs\n@@ fn main() {\n \
                 unchanged line\n-old line\n+new line\n*** Add File: b.txt\n+text\n*** Delete File: c.txt\n\
                 *** End Patch\nGive three unchanged lines around each change; `@@` names a line above it when \
                 that is not enough. `*** Move to: path` below Update File renames. All files change or none. \
                 The result shows the diff, so don't read the files again.",
                json!({"patch": {"type": "string"}}),
                &["patch"],
            ),
            shared,
            only_edits: false,
        }
    }

    /// The parts of a patch, when this one may do all of them.
    fn read<'a>(&self, patch: &'a str) -> Result<Vec<Part<'a>>, ToolError> {
        let parts = read(patch)?;
        let is_edit = |part: &&Part<'_>| matches!(part.action, Action::Update { to: None, .. });
        match parts.iter().find(|part| self.only_edits && !is_edit(part)) {
            Some(part) => Err(ToolError::Failed(format!(
                "You may change files that are there, and not make, move or delete one: your list of tools \
                 has `Edit` and no `Write`. {} was refused. Nothing was changed.",
                crate::paths::printable(part.path)
            ))),
            None => Ok(parts),
        }
    }
}

#[async_trait::async_trait]
impl Tool for ApplyPatch {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let args: Args = parse(&self.spec, input.clone())?;
        Ok(Access::Write { paths: self.shared.ask_for_all(&paths(&self.read(&args.patch)?), context)? })
    }

    fn only_for_edits(&self) -> Option<Arc<dyn Tool>> {
        Some(Arc::new(Self { only_edits: true, ..Self::new(Arc::clone(&self.shared)) }))
    }

    fn title(&self, input: &Value) -> String {
        let parts = input["patch"].as_str().and_then(|patch| read(patch).ok()).unwrap_or_default();
        let names: Vec<String> = parts.iter().map(|part| crate::paths::printable(part.path)).collect();
        names.join(", ")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        self.read(&args.patch)?;
        let (shared, here) = (Arc::clone(&self.shared), context.clone());
        let done = crate::tool::blocking(move || {
            let parts = read(&args.patch)?;
            let paths = shared.claim_all(&paths(&parts), &here)?;
            apply(&shared, &parts, &paths, &here)
        })
        .await?;
        Ok(errors::after(&self.shared, &context, done).await)
    }
}

/// Every path a patch touches, in its order. A move touches two.
fn paths<'a>(parts: &[Part<'a>]) -> Vec<&'a str> {
    parts
        .iter()
        .flat_map(|part| {
            let to = if let Action::Update { to, .. } = &part.action { *to } else { None };
            std::iter::once(part.path).chain(to)
        })
        .collect()
}

fn read(patch: &str) -> Result<Vec<Part<'_>>, ToolError> {
    let wrong = |line: usize, problem: &str| {
        ToolError::Failed(format!("The patch is wrong in line {}: {problem} Nothing was changed.", line + 1))
    };
    let mut parts: Vec<Part<'_>> = Vec::new();
    let mut has_begun = false;
    for (number, line) in patch.lines().enumerate() {
        if let Some(command) = line.trim_end().strip_prefix("*** ") {
            let after =
                |name: &str| command.strip_prefix(name).map(str::trim).filter(|path| !path.is_empty());
            if command == "Begin Patch" {
                has_begun = true;
            } else if command == "End Patch" {
                return finished(parts);
            } else if let Some(path) = after("Add File:") {
                parts.push(Part { path, action: Action::Add(String::new()) });
            } else if let Some(path) = after("Delete File:") {
                parts.push(Part { path, action: Action::Delete });
            } else if let Some(path) = after("Update File:") {
                parts.push(Part { path, action: Action::Update { to: None, hunks: Vec::new() } });
            } else {
                match (after("Move to:"), command, parts.last_mut().map(|part| &mut part.action)) {
                    (Some(path), _, Some(Action::Update { to, hunks })) if hunks.is_empty() => {
                        *to = Some(path)
                    }
                    (None, "End of File", Some(Action::Update { hunks, .. })) if !hunks.is_empty() => {
                        if let Some(hunk) = hunks.last_mut() {
                            hunk.at_end = true;
                        }
                    }
                    _ => return Err(wrong(number, &format!("`{}` is not known here.", line.trim_end()))),
                }
            }
            continue;
        }
        match parts.last_mut().map(|part| &mut part.action) {
            Some(Action::Add(text)) => match line.strip_prefix('+') {
                Some(line) => {
                    text.push_str(line);
                    text.push('\n');
                }
                None if line.trim().is_empty() => {}
                None => return Err(wrong(number, "each line of a new file starts with `+`.")),
            },
            Some(Action::Update { hunks, .. }) => {
                hunk_line(hunks, line).map_err(|problem| wrong(number, problem))?;
            }
            Some(Action::Delete) | None if line.trim().is_empty() => {}
            Some(Action::Delete) => return Err(wrong(number, "nothing follows below Delete File.")),
            // Some text or a code fence in front of the patch does no harm.
            None if !has_begun => {}
            None => return Err(wrong(number, "a line such as `*** Update File: path` comes first.")),
        }
    }
    // A cut answer must not be applied in half.
    Err(ToolError::Failed("The patch has no `*** End Patch` at its end. Nothing was changed.".into()))
}

fn hunk_line<'a>(hunks: &mut Vec<Hunk<'a>>, line: &'a str) -> Result<(), &'static str> {
    if let Some(below) = line.strip_prefix("@@") {
        // `@@ -1,3 +1,3 @@` has numbers, which models get wrong. The lines say more.
        let below = below.trim().trim_end_matches("@@").trim();
        let below = if below.starts_with('-') && below.contains('+') { "" } else { below };
        match hunks.last_mut() {
            // Two `@@` in a row lead from the outer to the inner place.
            Some(last) if last.old.is_empty() && last.new.is_empty() => last.below.push(below),
            _ => hunks.push(Hunk { below: vec![below], ..Hunk::default() }),
        }
        return Ok(());
    }
    if hunks.is_empty() {
        hunks.push(Hunk::default());
    }
    let Some(hunk) = hunks.last_mut() else { return Ok(()) };
    match line.chars().next() {
        Some('+') => hunk.new.push(&line[1..]),
        Some('-') => hunk.old.push(&line[1..]),
        Some(' ') => {
            hunk.old.push(&line[1..]);
            hunk.new.push(&line[1..]);
        }
        // An empty line whose space was lost.
        None => {
            hunk.old.push("");
            hunk.new.push("");
        }
        Some(_) => return Err("each line below `@@` starts with a space, `-` or `+`."),
    }
    Ok(())
}

fn finished(parts: Vec<Part<'_>>) -> Result<Vec<Part<'_>>, ToolError> {
    let fail = |problem: String| Err(ToolError::Failed(format!("{problem} Nothing was changed.")));
    if parts.is_empty() {
        return fail("The patch names no file.".into());
    }
    for (index, part) in parts.iter().enumerate() {
        if let Action::Update { to: None, hunks } = &part.action
            && hunks.iter().all(|hunk| hunk.old == hunk.new)
        {
            return fail(format!("The patch changes nothing in {}.", part.path));
        }
        if parts[..index].iter().any(|earlier| earlier.path == part.path) {
            return fail(format!("{} is in the patch twice; put its changes together.", part.path));
        }
    }
    Ok(parts)
}

fn apply(
    shared: &Shared,
    parts: &[Part<'_>],
    paths: &[Place],
    context: &ToolContext,
) -> Result<(ToolOutput, Vec<Changed>), ToolError> {
    let mut paths = paths.iter();
    let (mut changes, mut changed, mut diffs) = (Vec::new(), Vec::new(), Vec::new());
    let mut next = || paths.next().cloned().ok_or_else(|| ToolError::Failed("a path is missing".into()));
    for part in parts {
        let path = next()?;
        let name = shared.shown(&path, context);
        match &part.action {
            Action::Add(text) => {
                if path.exists() {
                    return Err(ToolError::Failed(format!(
                        "{name} exists already; use Update File. Nothing was changed."
                    )));
                }
                changes.push(FileChange {
                    path: path.real().to_owned(),
                    content: Some(text.clone().into_bytes()),
                });
                diffs.push(("Added", Diff::of(&name, "", text), name));
                changed.push(Changed {
                    path: path.to_path_buf(),
                    before: None,
                    after: text.clone(),
                    is_moved: false,
                });
            }
            Action::Delete => {
                let opened =
                    open::open(&path).map_err(|error| open::failed(shared, &path, context, &error))?;
                open::writable(&path, &name)?;
                let before = context.files.read(path.real(), &opened.file)?;
                let before = open::decode(&before, Encoding::Utf8).unwrap_or_default();
                diffs.push(("Deleted", Diff::of(&name, &before, ""), name));
                changes.push(FileChange { path: path.real().to_owned(), content: None });
            }
            Action::Update { to, hunks } => {
                let (encoding, before) = current(shared, &path, &name, context)?;
                let after = update(&name, &before, hunks)?;
                let (mut target, mut shown, mut verb) = (path.clone(), name.clone(), "Edited");
                if to.is_some() {
                    target = next()?;
                    shown = format!("{name} → {}", shared.shown(&target, context));
                    verb = "Moved";
                    if target.exists() {
                        return Err(ToolError::Failed(format!(
                            "{shown}: that file exists already. Nothing was changed."
                        )));
                    }
                    changes.push(FileChange { path: path.real().to_owned(), content: None });
                }
                changes.push(FileChange {
                    path: target.real().to_owned(),
                    content: Some(open::encode(&after, encoding)),
                });
                diffs.push((verb, Diff::of(&shown, &before, &after), shown));
                let before = to.is_none().then_some(before);
                changed.push(Changed { path: target.to_path_buf(), before, after, is_moved: to.is_some() });
            }
        }
    }
    context.files.apply(&context.call_id, changes)?;
    let budget = SHORT_DIFF / diffs.len();
    let text: Vec<String> = diffs
        .iter()
        .map(|(verb, diff, name)| {
            // The model wrote a new file a moment ago, and knows what it deleted.
            let shown = if matches!(*verb, "Added" | "Deleted") { String::new() } else { diff.short(budget) };
            format!("{verb} {name}, {}\n{shown}", diff.counts())
        })
        .collect();
    let display = match &diffs[..] {
        [(_, diff, _)] => diff.display(),
        several => {
            json!({"kind": "diffs", "files": several.iter().map(|(_, diff, _)| diff.display()).collect::<Vec<_>>()})
        }
    };
    Ok((ToolOutput { display: Some(display), ..ToolOutput::text(text.concat()) }, changed))
}

/// Hunks come in the order of the file, so each is looked for below the one before it.
fn update(name: &str, before: &str, hunks: &[Hunk<'_>]) -> Result<String, ToolError> {
    let mut text = before.to_owned();
    let mut from = 0;
    for (index, hunk) in hunks.iter().enumerate() {
        let fail = |problem: String| {
            ToolError::Failed(format!(
                "{name}, change {} of {}: {problem} Nothing was changed.",
                index + 1,
                hunks.len()
            ))
        };
        let mut is_led = false;
        for below in hunk.below.iter().filter(|below| !below.is_empty()) {
            let found = text[from..].split_inclusive('\n').scan(from, |at, line| {
                let start = *at;
                *at += line.len();
                Some((start + line.len(), line))
            });
            let mut fitting = found.filter(|(_, line)| line.trim() == below.trim()).map(|(end, _)| end);
            from = fitting.next().ok_or_else(|| fail(format!("no line `{below}` for `@@`.")))?;
            is_led = true;
        }
        if hunk.old.is_empty() {
            let at = if is_led { from } else { text.len() };
            let mut new = hunk.new.join("\n") + "\n";
            if at == text.len() && !text.is_empty() && !text.ends_with('\n') {
                new.insert(0, '\n');
            }
            text.insert_str(at, &new);
            from = at + new.len();
            continue;
        }
        let (old, new) = (
            hunk.old.join("\n") + "\n",
            if hunk.new.is_empty() { String::new() } else { hunk.new.join("\n") + "\n" },
        );
        let rest = &text[from..];
        // The line above says where: then the first place below it is the one.
        let mut places = matching::find(rest, &old, &new, is_led || hunk.at_end)
            .map_err(|miss| match miss {
                Miss::Several(lines) => {
                    let above = matching::line_at(&text, from) - 1;
                    let lines: Vec<String> =
                        lines.iter().take(10).map(|line| (line + above).to_string()).collect();
                    fail(format!(
                        "its lines are there {} times, at {}. Add more lines around it, or a `@@` line.",
                        lines.len(),
                        lines.join(", ")
                    ))
                }
                Miss::Nowhere => {
                    let closest = matching::closest(&text, &old).map(|range| {
                        let lines: Vec<&str> = text.lines().skip(range.start).take(range.len()).collect();
                        format!(" The closest text is:\n{}\n", lines.join("\n"))
                    });
                    fail(format!("its lines are not there.{}", closest.unwrap_or_default()))
                }
            })?
            .places;
        let place = if hunk.at_end { places.pop() } else { places.drain(..).next() };
        let Some((range, new)) = place else { return Err(fail("its lines are not there.".into())) };
        text.replace_range(from + range.start..from + range.end, &new);
        from += range.start + new.len();
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updated(before: &str, body: &str) -> Result<String, String> {
        let patch = format!("*** Begin Patch\n*** Update File: a\n{body}\n*** End Patch");
        let parts = read(&patch).map_err(|error| error.to_string())?;
        let Action::Update { hunks, .. } = &parts[0].action else { panic!() };
        update("a", before, hunks).map_err(|error| error.to_string())
    }

    #[test]
    fn hunks_find_their_place_in_order() {
        let file = "fn a() {\n    x\n}\nfn b() {\n    x\n}\n";
        assert_eq!(
            updated(file, "@@ fn b() {\n-    x\n+    y").unwrap(),
            "fn a() {\n    x\n}\nfn b() {\n    y\n}\n"
        );
        assert_eq!(
            updated(file, " fn a() {\n-    x\n+    1\n@@\n fn b() {\n-    x\n+    2").unwrap(),
            "fn a() {\n    1\n}\nfn b() {\n    2\n}\n"
        );
        assert_eq!(
            updated(file, "@@ fn a() {\n+    first").unwrap(),
            file.replacen("    x", "    first\n    x", 1)
        );
        assert_eq!(updated("a", "+b").unwrap(), "a\nb\n");
        assert_eq!(updated("x\ny\nx\n", "@@\n-x\n+z\n*** End of File").unwrap(), "x\ny\nz\n");
    }

    #[test]
    fn a_doubt_or_a_cut_patch_changes_nothing() {
        let error = updated("x\ny\nx\n", "@@\n-x\n+z").unwrap_err();
        assert!(error.contains("2 times, at 1, 3"), "{error}");
        assert!(updated("a\n", "@@ nowhere\n-a").unwrap_err().contains("no line `nowhere`"));
        assert!(updated("a\n", "@@\n-b\n+c").unwrap_err().contains("not there"));
        assert!(updated("a\n", "@@\nwrong").unwrap_err().contains("in line 4"));
        assert!(updated("a\n", "@@\n a").unwrap_err().contains("changes nothing"));
        let cut = read("*** Begin Patch\n*** Add File: a\n+x").unwrap_err().to_string();
        assert!(cut.contains("no `*** End Patch`"), "{cut}");
    }
}
