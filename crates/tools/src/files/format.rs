//! The layout of a file after an edit, made by the project's own formatter.

use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use blinkcode_api::{
    CommandRequest, CommandRunner, Confinement, FileChange, Stream, ToolContext, ToolOutput,
};
use blinkcode_protocol::{ToolContent, away};
use tokio::{sync::mpsc, time::timeout};

use super::{diff::Diff, edit::with_anchors, errors::Changed, open};
use crate::place::Place;
use crate::{
    EditForm, Helper,
    tool::{Shared, lock},
};

/// An edit never waits longer for its layout.
const LONGEST: Duration = Duration::from_secs(5);
const SHORT_DIFF: usize = 2_000;

/// The formatters of one session. They read the settings of the project and some run code of
/// it, so make this only for a project the person trusts.
pub struct Formatters {
    named: BTreeMap<String, String>,
    /// Those that took too long once. No later edit waits for them.
    too_slow: Mutex<HashSet<String>>,
}

struct Formatter {
    name: String,
    /// Gets the text on its input and prints it laid out. `$FILE` is the path.
    command: String,
    helper: Helper,
}

struct TooSlow;

impl Formatters {
    /// `named` are the person's own, by the ending of a file. An empty one switches it off.
    pub fn new(named: BTreeMap<String, String>) -> Self {
        Self { named, too_slow: Mutex::default() }
    }

    fn find(&self, file: &Path, project: &Path) -> Option<Formatter> {
        let ending = file.extension()?.to_str()?;
        if let Some(command) = self.named.get(ending) {
            let name = command.split_whitespace().next()?.to_owned();
            return Some(Formatter { name, command: command.clone(), helper: Helper::Named });
        }
        let around = Around { file, project };
        let with = |name: &str, args: &str| {
            let program = around.program(name)?;
            let program = program.to_str()?.replace('\'', r"'\''");
            let command = format!("'{program}' {args}");
            Some(Formatter { name: name.to_owned(), command, helper: Helper::Found })
        };
        match ending {
            "go" => with("gofmt", ""),
            "rs" => {
                around.holds("Cargo.toml", "")?;
                with("rustfmt", &format!("--edition {}", around.edition()))
            }
            "py" | "pyi" if around.holds("pyproject.toml", "[tool.black").is_some() => {
                with("black", "-q --stdin-filename \"$FILE\" -")
            }
            "py" | "pyi" => {
                ["ruff.toml", ".ruff.toml"]
                    .iter()
                    .find_map(|name| around.holds(name, ""))
                    .or_else(|| around.holds("pyproject.toml", "[tool.ruff"))?;
                with("ruff", "format --quiet --stdin-filename \"$FILE\" -")
            }
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "json" | "css" | "scss"
            | "html" | "vue" | "svelte" | "md" | "mdx" | "yaml" | "yml" | "graphql" => {
                if ["biome.json", "biome.jsonc"].iter().any(|name| around.holds(name, "").is_some()) {
                    return with("biome", "format --stdin-file-path=\"$FILE\"");
                }
                PRETTIER
                    .iter()
                    .find_map(|name| around.holds(name, ""))
                    .or_else(|| around.holds("package.json", "\"prettier\":"))?;
                with("prettier", "--stdin-filepath \"$FILE\"")
            }
            _ => None,
        }
    }

    /// `None` when it fails or can't be started. The edit stays as it is then.
    async fn run(
        &self,
        formatter: &Formatter,
        file: &Path,
        text: &str,
        commands: &dyn CommandRunner,
        confinement: &Confinement,
    ) -> Result<Option<String>, TooSlow> {
        let (Some(folder), Some(name)) = (file.parent(), file.to_str()) else { return Ok(None) };
        let request = CommandRequest {
            // It has to see the end of its input, and only a pipe inside the shell has one.
            command: format!("head -c {} | {}", text.len(), formatter.command),
            cwd: folder.to_owned(),
            env: vec![
                ("FILE".into(), name.to_owned()),
                // The stand-in that rustup puts on PATH must not fetch a toolchain.
                ("RUSTUP_AUTO_INSTALL".into(), "0".into()),
            ],
            confinement: confinement.clone(),
            terminal: None,
        };
        let work = async {
            let mut command = commands.start(request).await.ok()?;
            let mut output = std::mem::replace(command.output(), mpsc::channel(1).1);
            let read = async {
                let mut all = Vec::new();
                while let Some(part) = output.recv().await {
                    if part.stream == Stream::Out {
                        all.extend(part.bytes);
                    }
                }
                all
            };
            // One that has read enough may close its input early.
            let (_, all) = tokio::join!(command.write(text.as_bytes()), read);
            let is_done = command.wait().await == Ok(0);
            String::from_utf8(all).ok().filter(|new| is_done && !new.trim().is_empty())
        };
        timeout(LONGEST, work).await.map_err(|_| TooSlow)
    }
}

const PRETTIER: &[&str] = &[
    ".prettierrc",
    ".prettierrc.json",
    ".prettierrc.yaml",
    ".prettierrc.yml",
    ".prettierrc.js",
    ".prettierrc.cjs",
    ".prettierrc.mjs",
    ".prettierrc.toml",
    "prettier.config.js",
    "prettier.config.cjs",
    "prettier.config.mjs",
    "prettier.config.ts",
];

/// The folders from a file up to the project.
struct Around<'a> {
    file: &'a Path,
    project: &'a Path,
}

impl Around<'_> {
    fn folders(&self) -> impl Iterator<Item = &Path> {
        self.file.ancestors().skip(1).take_while(|folder| folder.starts_with(self.project))
    }

    /// The nearest file of this name with these words in it.
    fn holds(&self, name: &str, words: &str) -> Option<PathBuf> {
        self.folders().map(|folder| folder.join(name)).find(|path| {
            away(path).is_none()
                && path.is_file()
                && (words.is_empty() || std::fs::read_to_string(path).is_ok_and(|text| text.contains(words)))
        })
    }

    /// The project's own copy, else the person's.
    fn program(&self, name: &str) -> Option<PathBuf> {
        let own = self
            .folders()
            .flat_map(|folder| ["node_modules/.bin", ".venv/bin"].map(|place| folder.join(place)))
            .collect::<Vec<_>>();
        let path = std::env::var_os("PATH").unwrap_or_default();
        own.into_iter()
            .chain(std::env::split_paths(&path))
            .map(|folder| folder.join(name))
            .find(|path| path.is_absolute() && away(path).is_none() && path.is_file())
    }

    /// In a workspace the outer `Cargo.toml` says it.
    fn edition(&self) -> String {
        self.folders()
            .map(|folder| folder.join("Cargo.toml"))
            .filter(|file| away(file).is_none())
            .filter_map(|file| std::fs::read_to_string(file).ok())
            .find_map(|text| {
                let line = text.lines().find(|line| {
                    line.trim_start()
                        .strip_prefix("edition")
                        .is_some_and(|rest| rest.trim_start().starts_with('='))
                })?;
                let year: String = line.chars().filter(char::is_ascii_digit).collect();
                (year.len() == 4).then_some(year)
            })
            .unwrap_or_else(|| "2021".to_owned())
    }
}

/// Lays out what an edit changed, and tells the model what became of its text.
///
/// Only files that were laid out before, and new ones: else the change of one line would bring
/// changes everywhere, and nobody could review it.
pub async fn after(shared: &Shared, context: &ToolContext, output: &mut ToolOutput, changed: &mut [Changed]) {
    let Some(formatters) = &shared.options.formatters else { return };
    let is_one = changed.len() == 1;
    for file in changed.iter_mut().filter(|file| !file.is_moved) {
        let Some(formatter) = formatters.find(&file.path, &context.cwd) else { continue };
        if lock(&formatters.too_slow).contains(&formatter.command) {
            continue;
        }
        let Some(confinement) = shared.hold(context, formatter.helper) else { continue };
        let run = |text| formatters.run(&formatter, &file.path, text, &*context.commands, &confinement);
        let new = async {
            if let Some(before) = &file.before
                && !before.is_empty()
                && run(before).await?.as_ref() != Some(before)
            {
                return Ok(None);
            }
            Ok(run(&file.after).await?.filter(|new| *new != file.after))
        };
        let new = tokio::select! {
            new = new => new,
            // The edit is made. Only its layout is left as it is.
            () = context.cancel.cancelled() => return,
        };
        let new = match new {
            Ok(Some(new)) => new,
            Ok(None) => continue,
            Err(TooSlow) => {
                lock(&formatters.too_slow).insert(formatter.command);
                let text = format!(
                    "[{} took more than {} s, so it lays out nothing more in this session.]",
                    formatter.name,
                    LONGEST.as_secs()
                );
                output.content.push(ToolContent::Text { text });
                continue;
            }
        };
        let name = shared.shown(&file.path, context);
        if write(context, &file.path, &new).await.is_none() {
            continue;
        }
        let shown = match shared.options.edit_form {
            EditForm::Replace | EditForm::Patch | EditForm::Every => {
                Diff::of(&name, &file.after, &new).short(SHORT_DIFF)
            }
            EditForm::Anchors => with_anchors(&file.after, &new),
        };
        output
            .content
            .push(ToolContent::Text { text: format!("{} then changed it:\n{shown}", formatter.name) });
        if is_one {
            let before = file.before.as_deref().unwrap_or_default();
            output.display = Some(Diff::of(&name, before, &new).display());
        }
        file.after = new;
    }
}

/// Part of the same call, so one undo takes both back.
async fn write(context: &ToolContext, path: &Path, text: &str) -> Option<()> {
    let (files, call, path, text) =
        (context.files.clone(), context.call_id.clone(), path.to_owned(), text.to_owned());
    crate::tool::blocking(move || {
        let failed = |error: std::io::Error| blinkcode_api::ToolError::Failed(error.to_string());
        let open::Kind::Text(encoding) = open::open(&Place::of(path.clone())).map_err(failed)?.kind else {
            return Ok(false);
        };
        let content = Some(open::encode(&text, encoding));
        files.apply(&call, vec![FileChange { path, content }]).map(|()| true)
    })
    .await
    .ok()
    .filter(|is_done| *is_done)
    .map(|_| ())
}
