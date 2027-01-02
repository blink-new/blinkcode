//! `Glob`: files by name, the newest first.

use std::{
    cmp::Reverse,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::Access;
use globset::{GlobBuilder, GlobMatcher};
use ignore::{DirEntry, WalkBuilder, WalkState};
use serde::Deserialize;
use serde_json::{Value, json};

use super::LONGEST;
use crate::place::{Folder, Place};
use crate::{
    args::parse,
    tool::{Form, Shared, from_spec, lock, shown, spec},
    walk::PassedBy,
};

const MOST: usize = 100;

pub struct Glob {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    pattern: String,
    path: Option<String>,
}

impl Glob {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            spec: spec(
                "Glob",
                "Find files by name, newest first.",
                json!({
                    "pattern": {"type": "string"},
                    "path": {"type": "string"},
                }),
                &["pattern"],
            ),
            shared,
        }
    }

    /// An absolute pattern brings its own folder.
    fn place(args: &Args) -> (PathBuf, Pattern) {
        let folder =
            PathBuf::from(args.path.as_deref().filter(|path| !path.trim().is_empty()).unwrap_or("."));
        let pattern = args.pattern.trim().trim_start_matches("./");
        let mut fixed = PathBuf::new();
        let mut rest = Vec::new();
        for part in Path::new(pattern).components() {
            let text = part.as_os_str().to_string_lossy();
            if rest.is_empty() && !text.contains(['*', '?', '[', '{']) {
                fixed.push(part);
            } else {
                rest.push(text.into_owned());
            }
        }
        if rest.is_empty() {
            // A plain name: look for it as one.
            let name = fixed.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            fixed.pop();
            rest.push(globset::escape(&name));
        }
        // Start as deep as the pattern allows: a million files elsewhere cost nothing.
        let is_anywhere = !pattern.contains(['/', '\\']);
        let rest = Pattern { text: rest.join("/"), is_name: is_anywhere };
        (
            if fixed.components().any(|part| part != Component::CurDir) {
                folder.join(fixed)
            } else {
                folder
            },
            rest,
        )
    }
}

#[async_trait::async_trait]
impl Tool for Glob {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let args: Args = parse(&self.spec, input.clone())?;
        let (folder, _) = Self::place(&args);
        Ok(Access::Read { paths: self.shared.ask_for(&folder.to_string_lossy(), context)? })
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "pattern")
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        true
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let (folder, pattern) = Self::place(&args);
        let glob = GlobBuilder::new(&pattern.text)
            .literal_separator(true)
            .build()
            .map_err(|error| ToolError::Failed(format!("`pattern` is not a file pattern: {}", error.kind())))?
            .compile_matcher();
        let glob = Wanted { glob, is_name: pattern.is_name };
        let root = self.shared.claim(&folder.to_string_lossy(), &context)?;
        let shared = Arc::clone(&self.shared);
        crate::tool::blocking(move || {
            if !root.exists() {
                return Err(crate::paths::missing(&root, &shared.folder(&context), &context));
            }
            find(&shared, &root, &glob, &context)
        })
        .await
    }
}

fn find(
    shared: &Shared,
    root: &Place,
    glob: &Wanted,
    context: &ToolContext,
) -> Result<ToolOutput, ToolError> {
    let passed = PassedBy::default();
    let files = || {
        let skips = (shared.options.passes_over)(root.real(), false);
        crate::walk::files(root, shared.confinement(root.real(), context), skips, &passed)
    };
    let found = look(&files(), root, glob, LONGEST, context);
    if context.cancel.is_cancelled() {
        return Err(ToolError::Interrupted("the search was stopped".into()));
    }
    // The walk goes by names, so only what is really below the place that was allowed is named.
    let is_there = |path: &&PathBuf| {
        let place = root.below((*path).clone());
        let folder = place.real().parent().and_then(|folder| Folder::open(folder).ok());
        folder.zip(place.real().file_name()).is_some_and(|(folder, name)| folder.has(name))
    };
    let list = |paths: &[PathBuf]| {
        paths.iter().filter(is_there).map(|path| shared.shown(path, context)).collect::<Vec<_>>().join("\n")
    };
    let mut text = list(&found.newest);
    if found.count > found.newest.len() {
        text.push_str(&format!(
            "\n[the newest {} of {} files; use a narrower pattern]",
            found.newest.len(),
            found.count
        ));
    }
    if found.count == 0 && !found.folders.is_empty() {
        text = format!("No file, but these folders:\n{}", list(&found.folders));
    } else if found.count == 0 {
        text = "No file fits.".to_owned();
        let mut all = files();
        all.ignore(false).git_ignore(false).git_global(false).git_exclude(false).parents(false);
        let ignored = look(&all, root, glob, Duration::from_secs(2), context);
        if ignored.count > 0 {
            let some = &ignored.newest[..ignored.newest.len().min(5)];
            text.push_str(&format!(" {} ignored files do, such as:\n{}", ignored.count, list(some)));
        }
    }
    if let Some(passed) = passed.said(|folder| shared.shown(folder, context)) {
        text.push_str(&format!("\n{passed}"));
    }
    if found.unfinished {
        text.push_str(&format!(
            "\n[stopped after {} s; name a folder in `path` to see all]",
            LONGEST.as_secs()
        ));
    }
    Ok(ToolOutput::text(text))
}

struct Pattern {
    text: String,
    /// Without a folder in it, so it fits a name in any folder.
    is_name: bool,
}

struct Wanted {
    glob: GlobMatcher,
    is_name: bool,
}

impl Wanted {
    fn fits(&self, entry: &DirEntry, root: &Path) -> bool {
        if self.is_name {
            return self.glob.is_match(entry.file_name());
        }
        self.glob.is_match(entry.path().strip_prefix(root).unwrap_or(entry.path()))
    }
}

struct Found {
    newest: Vec<PathBuf>,
    count: usize,
    folders: Vec<PathBuf>,
    unfinished: bool,
}

fn look(walk: &WalkBuilder, root: &Path, glob: &Wanted, limit: Duration, context: &ToolContext) -> Found {
    let until = Instant::now() + limit;
    let (count, unfinished) = (AtomicUsize::new(0), AtomicBool::new(false));
    let best: Mutex<Vec<(Reverse<SystemTime>, PathBuf)>> = Mutex::default();
    let folders: Mutex<Vec<PathBuf>> = Mutex::default();
    walk.build_parallel().run(|| {
        Box::new(|entry| {
            if context.cancel.is_cancelled() {
                return WalkState::Quit;
            }
            if Instant::now() > until {
                unfinished.store(true, Ordering::Relaxed);
                return WalkState::Quit;
            }
            // A folder that can't be read is passed by.
            let Ok(entry) = entry else { return WalkState::Continue };
            if entry.depth() == 0 || !glob.fits(&entry, root) {
                return WalkState::Continue;
            }
            if entry.file_type().is_some_and(|kind| kind.is_dir()) {
                let mut folders = lock(&folders);
                if folders.len() < MOST {
                    folders.push(entry.into_path());
                }
                return WalkState::Continue;
            }
            count.fetch_add(1, Ordering::Relaxed);
            let changed = entry
                .metadata()
                .ok()
                .and_then(|about| about.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let mut best = lock(&best);
            best.push((Reverse(changed), entry.into_path()));
            if best.len() > 10_000 {
                keep_newest(&mut best);
            }
            WalkState::Continue
        })
    });
    let mut best = best.into_inner().unwrap_or_default();
    keep_newest(&mut best);
    let mut folders = folders.into_inner().unwrap_or_default();
    folders.sort_unstable();
    Found {
        newest: best.into_iter().map(|(_, path)| path).collect(),
        count: count.into_inner(),
        folders,
        unfinished: unfinished.into_inner(),
    }
}

fn keep_newest(best: &mut Vec<(Reverse<SystemTime>, PathBuf)>) {
    best.sort_unstable();
    best.truncate(MOST);
}
