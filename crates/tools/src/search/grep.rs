//! `Grep`: text in files.

use std::{
    cmp::Reverse,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Instant, SystemTime},
};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::Access;
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkMatch};
use ignore::{WalkBuilder, WalkState, overrides::OverrideBuilder, types::TypesBuilder};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{LONGEST, TEXT};
use crate::place::{Opener, Place};
use crate::{
    args::parse,
    tool::{Form, Shared, floor, from_spec, lock, quiet, shown, spec},
    walk::PassedBy,
};

const LINES: usize = 200;
const FILES: usize = 100;
/// Longer lines are cut around the match.
const LINE: usize = 400;
/// A search thread holds no more than this. A file with a longer line is passed by.
const HEAP: usize = 64 * 1024 * 1024;
/// Matching files beyond this are counted, not kept.
const KEPT_FILES: usize = 200_000;
const KEPT_TEXT: usize = 32 * 1024 * 1024;

pub struct Grep {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    pattern: String,
    path: Option<String>,
    glob: Option<String>,
    r#type: Option<String>,
    output_mode: Option<String>,
    #[serde(rename = "-i", default)]
    ignore_case: bool,
    #[serde(rename = "-n")]
    numbers: Option<bool>,
    #[serde(rename = "-A")]
    after: Option<usize>,
    #[serde(rename = "-B")]
    before: Option<usize>,
    #[serde(rename = "-C")]
    around: Option<usize>,
    #[serde(default)]
    multiline: bool,
    head_limit: Option<usize>,
    offset: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Files,
    Content,
    Count,
}

impl Grep {
    pub fn new(shared: Arc<Shared>) -> Self {
        let lines = json!({"type": "integer", "minimum": 0, "maximum": 1000});
        Self {
            spec: spec(
                "Grep",
                "Search files with a regex. Skips ignored files.",
                json!({
                    "pattern": {"type": "string"},
                    "path": {"type": "string"},
                    "glob": {"type": "string"},
                    "output_mode": {"type": "string", "enum": ["files_with_matches", "content", "count"]},
                    "-i": {"type": "boolean"},
                    "-C": lines,
                    "head_limit": {"type": "integer", "minimum": 0},
                    "type": quiet(json!({"type": "string"})),
                    "-n": quiet(json!({"type": "boolean"})),
                    "-A": quiet(lines.clone()),
                    "-B": quiet(lines.clone()),
                    "multiline": quiet(json!({"type": "boolean"})),
                    "offset": quiet(json!({"type": "integer", "minimum": 0})),
                }),
                &["pattern"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for Grep {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let path = input["path"].as_str().filter(|path| !path.trim().is_empty()).unwrap_or(".");
        Ok(Access::Read { paths: self.shared.ask_for(path, context)? })
    }

    fn title(&self, input: &Value) -> String {
        let place = ["path", "glob", "type"].iter().find_map(|name| input[*name].as_str());
        match place {
            Some(place) => format!("{} in {}", shown(input, "pattern"), crate::paths::printable(place)),
            None => shown(input, "pattern"),
        }
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        true
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let path = args.path.as_deref().filter(|path| !path.trim().is_empty()).unwrap_or(".");
        let root = self.shared.claim(path, &context)?;
        let shared = Arc::clone(&self.shared);
        crate::tool::blocking(move || {
            if !root.exists() {
                return Err(crate::paths::missing(&root, &shared.folder(&context), &context));
            }
            Search::new(&args, &root, &shared, &context)?.run(&shared, &context)
        })
        .await
    }
}

struct Search {
    matcher: RegexMatcher,
    walk: WalkBuilder,
    passed: PassedBy,
    root: Place,
    mode: Mode,
    numbers: bool,
    before: usize,
    after: usize,
    multiline: bool,
    limit: usize,
    offset: usize,
    note: Option<String>,
}

struct Hits {
    path: PathBuf,
    changed: Reverse<SystemTime>,
    /// Lines ready to show, for `content`.
    lines: Vec<String>,
    count: usize,
}

impl Search {
    fn new(args: &Args, root: &Place, shared: &Shared, context: &ToolContext) -> Result<Self, ToolError> {
        let mode = match args.output_mode.as_deref() {
            Some("content") => Mode::Content,
            Some("count") => Mode::Count,
            _ => Mode::Files,
        };
        // A line end in the pattern can only mean that a match may span lines.
        let multiline = args.multiline || args.pattern.contains("\\n") || args.pattern.contains('\n');
        let (matcher, note) = matcher(&args.pattern, args.ignore_case, multiline, args.multiline)?;
        let skips = (shared.options.passes_over)(root.real(), true);
        let passed = PassedBy::default();
        let mut walk = crate::walk::files(root, shared.confinement(root.real(), context), skips, &passed);
        if let Some(globs) = &args.glob {
            let mut only = OverrideBuilder::new(&**root);
            for glob in split_globs(globs) {
                only.add(&glob).map_err(|error| ToolError::Failed(format!("`glob`: {error}")))?;
            }
            walk.overrides(only.build().map_err(|error| ToolError::Failed(format!("`glob`: {error}")))?);
        }
        if let Some(name) = &args.r#type {
            let name = name.trim().trim_start_matches('.').to_lowercase();
            let mut types = TypesBuilder::new();
            types.add_defaults();
            if !types.definitions().iter().any(|known| known.name() == name) {
                // An unknown language is most often a file ending.
                types
                    .add(&name, &format!("*.{name}"))
                    .map_err(|error| ToolError::Failed(format!("`type`: {error}. Use `glob` instead.")))?;
            }
            types.select(&name);
            walk.types(types.build().map_err(|error| ToolError::Failed(format!("`type`: {error}")))?);
        }
        let usual = if mode == Mode::Content { LINES } else { FILES };
        let around = args.around.unwrap_or(0);
        Ok(Self {
            matcher,
            walk,
            passed,
            root: root.clone(),
            mode,
            numbers: args.numbers.unwrap_or(true),
            before: args.before.unwrap_or(around),
            after: args.after.unwrap_or(around),
            multiline,
            limit: args.head_limit.map_or(usual, |limit| if limit == 0 { usize::MAX } else { limit }),
            offset: args.offset.unwrap_or(0),
            note,
        })
    }

    fn searcher(&self) -> Searcher {
        let (before, after) = if self.mode == Mode::Content { (self.before, self.after) } else { (0, 0) };
        SearcherBuilder::new()
            .line_number(true)
            .before_context(before)
            .after_context(after)
            .multi_line(self.multiline)
            .binary_detection(BinaryDetection::quit(0))
            .heap_limit(Some(HEAP))
            .build()
    }

    fn run(&self, shared: &Shared, context: &ToolContext) -> Result<ToolOutput, ToolError> {
        let until = Instant::now() + LONGEST;
        let found: Mutex<Vec<Hits>> = Mutex::default();
        let (searched, size) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let (late, full) = (AtomicBool::new(false), AtomicBool::new(false));
        self.walk.build_parallel().run(|| {
            let (mut searcher, matcher) = (self.searcher(), self.matcher.clone());
            let mut opener = Opener::default();
            let (found, searched, size, late, full) = (&found, &searched, &size, &late, &full);
            Box::new(move |entry| {
                if context.cancel.is_cancelled() || full.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }
                if Instant::now() > until {
                    late.store(true, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                // A folder or file that can't be read is passed by.
                let Ok(entry) = entry else { return WalkState::Continue };
                // Pipes and sockets would never end. A link is followed only when it was named.
                let is_file = if entry.depth() == 0 {
                    entry.path().is_file()
                } else {
                    entry.file_type().is_some_and(|kind| kind.is_file())
                };
                if !is_file {
                    return WalkState::Continue;
                }
                searched.fetch_add(1, Ordering::Relaxed);
                let mut sink =
                    Lines { search: self, matcher: &matcher, lines: Vec::new(), count: 0, bytes: 0 };
                let Ok(file) = opener.open(&self.root.below(entry.path().to_owned())) else {
                    return WalkState::Continue;
                };
                let done = searcher.search_file(&matcher, &file, &mut sink);
                if done.is_err() || sink.count == 0 {
                    return WalkState::Continue;
                }
                let (lines, count, bytes) = (sink.lines, sink.count, sink.bytes);
                let changed = if self.mode == Mode::Files {
                    file.metadata()
                        .ok()
                        .and_then(|about| about.modified().ok())
                        .unwrap_or(SystemTime::UNIX_EPOCH)
                } else {
                    SystemTime::UNIX_EPOCH
                };
                let mut found = lock(found);
                found.push(Hits { path: entry.into_path(), changed: Reverse(changed), lines, count });
                if found.len() >= KEPT_FILES || size.fetch_add(bytes, Ordering::Relaxed) + bytes > KEPT_TEXT {
                    full.store(true, Ordering::Relaxed);
                }
                WalkState::Continue
            })
        });
        if context.cancel.is_cancelled() {
            return Err(ToolError::Interrupted("the search was stopped".into()));
        }
        let mut found = found.into_inner().unwrap_or_default();
        found.sort_unstable_by(|a, b| (a.changed, &a.path).cmp(&(b.changed, &b.path)));

        let mut text = match self.mode {
            _ if found.is_empty() => nothing(searched.into_inner()),
            Mode::Files => self.files(&found, shared, context),
            Mode::Count => self.counts(&found, shared, context),
            Mode::Content => self.content(&found, shared, context),
        };
        if let Some(note) = &self.note {
            text.push_str(&format!("\n[{note}]"));
        }
        if let Some(passed) = self.passed.said(|folder| shared.shown(folder, context)) {
            text.push_str(&format!("\n{passed}"));
        }
        if late.into_inner() {
            text.push_str(&format!(
                "\n[stopped after {} s, there may be more; name a folder in `path`]",
                LONGEST.as_secs()
            ));
        } else if full.into_inner() {
            text.push_str("\n[too many matches to see all; use a narrower pattern or `path`]");
        }
        Ok(ToolOutput::text(text))
    }

    fn files(&self, found: &[Hits], shared: &Shared, context: &ToolContext) -> String {
        let lines = found.iter().map(|hits| shared.shown(&hits.path, context));
        self.page(lines, found.len(), "files")
    }

    fn counts(&self, found: &[Hits], shared: &Shared, context: &ToolContext) -> String {
        let total: usize = found.iter().map(|hits| hits.count).sum();
        let lines = found.iter().map(|hits| format!("{}:{}", shared.shown(&hits.path, context), hits.count));
        format!(
            "{}\n[{total} matching lines in {} files]",
            self.page(lines, found.len(), "files"),
            found.len()
        )
    }

    /// Every file once, and its lines below it. Naming it on each line costs more to read.
    fn content(&self, found: &[Hits], shared: &Shared, context: &ToolContext) -> String {
        let one_file = self.root.is_file();
        let (mut out, mut skipped, mut shown) = (String::new(), 0, 0);
        let mut more = false;
        'files: for hits in found {
            let mut named = one_file;
            for line in &hits.lines {
                if skipped < self.offset {
                    skipped += 1;
                    continue;
                }
                if shown >= self.limit || out.len() > TEXT {
                    more = true;
                    break 'files;
                }
                if !named {
                    let gap = if out.is_empty() { "" } else { "\n" };
                    out.push_str(&format!("{gap}{}\n", shared.shown(&hits.path, context)));
                    named = true;
                }
                out.push_str(line);
                out.push('\n');
                shown += 1;
            }
        }
        if shown == 0 {
            return format!("[there are no more than {skipped} lines]");
        }
        if more {
            out.push_str(&format!("[more; go on with offset={}]", self.offset + shown));
        }
        out.trim_end_matches('\n').to_owned()
    }

    fn page(&self, lines: impl Iterator<Item = String>, total: usize, what: &str) -> String {
        let (mut out, mut shown) = (String::new(), 0);
        for line in lines.skip(self.offset).take(self.limit) {
            if out.len() > TEXT {
                break;
            }
            out.push_str(&line);
            out.push('\n');
            shown += 1;
        }
        let end = self.offset + shown;
        if end < total {
            out.push_str(&format!("[{shown} of {total} {what}; go on with offset={end}]"));
        }
        out.trim_end_matches('\n').to_owned()
    }
}

fn nothing(searched: usize) -> String {
    match searched {
        0 => "No file was searched: none here fits `glob`, `type` and the ignore files.".to_owned(),
        1 => "No match in this file.".to_owned(),
        _ => format!("No match in {searched} files."),
    }
}

/// `*.ts, *.tsx` and `*.{ts,tsx}` are both written.
fn split_globs(globs: &str) -> Vec<String> {
    let (mut out, mut depth) = (vec![String::new()], 0_usize);
    for c in globs.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' | ' ' if depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out.retain(|glob| !glob.is_empty());
    out
}

fn matcher(
    pattern: &str,
    ignore_case: bool,
    multiline: bool,
    dot_spans: bool,
) -> Result<(RegexMatcher, Option<String>), ToolError> {
    let build = |literal: bool| {
        let mut builder = RegexMatcherBuilder::new();
        builder.case_insensitive(ignore_case).multi_line(true).fixed_strings(literal);
        if multiline {
            builder.dot_matches_new_line(dot_spans);
        } else {
            builder.line_terminator(Some(b'\n'));
        }
        builder.build(pattern)
    };
    let error = match build(false) {
        Ok(matcher) => return Ok((matcher, None)),
        Err(error) => error.to_string(),
    };
    if error.contains("look-around") || error.contains("backreference") {
        return Err(ToolError::Failed(
            "`pattern` uses look-around or a backreference, which this search doesn't know. Search for the \
             plain part, or use `grep -P` in Bash."
                .to_owned(),
        ));
    }
    // `foo(` and `interface{}` are no regex, so they can only be meant as they are.
    match build(true) {
        Ok(matcher) => {
            Ok((matcher, Some("`pattern` is not a valid regex, so it was searched as plain text".into())))
        }
        Err(_) => Err(ToolError::Failed(format!("`pattern` can't be used: {error}"))),
    }
}

/// Takes the lines of one file, no more than can be shown.
struct Lines<'a> {
    search: &'a Search,
    matcher: &'a RegexMatcher,
    lines: Vec<String>,
    count: usize,
    bytes: usize,
}

impl Lines<'_> {
    fn push(&mut self, number: Option<u64>, sign: char, line: &[u8], matched: bool) {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let at = if matched && line.len() > LINE {
            self.matcher.find(line).ok().flatten().map_or(0, |found| found.start())
        } else {
            0
        };
        let text = cut(line, at);
        let text = match number.filter(|_| self.search.numbers) {
            Some(number) => format!("{number}{sign}{text}"),
            None => text,
        };
        self.bytes += text.len();
        self.lines.push(text);
    }

    fn is_full(&self) -> bool {
        self.lines.len() > self.search.offset.saturating_add(self.search.limit)
    }
}

fn cut(line: &[u8], at: usize) -> String {
    if line.len() <= LINE {
        return String::from_utf8_lossy(line).into_owned();
    }
    let from = at.saturating_sub(LINE / 4);
    let part = String::from_utf8_lossy(&line[from..(from + LINE + 8).min(line.len())]);
    let part = part.trim_matches('\u{fffd}');
    let end = floor(part, LINE);
    let (before, after) = (if from > 0 { "…" } else { "" }, if from + LINE < line.len() { "…" } else { "" });
    format!("{before}{}{after}", &part[..end])
}

impl Sink for Lines<'_> {
    type Error = std::io::Error;

    fn matched(&mut self, _: &Searcher, found: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        self.count += 1;
        match self.search.mode {
            Mode::Files => Ok(false),
            Mode::Count => Ok(true),
            Mode::Content => {
                for (index, line) in found.lines().enumerate() {
                    self.push(found.line_number().map(|number| number + index as u64), ':', line, true);
                }
                Ok(!self.is_full())
            }
        }
    }

    fn context(&mut self, _: &Searcher, context: &SinkContext<'_>) -> Result<bool, Self::Error> {
        self.push(context.line_number(), '-', context.bytes(), false);
        Ok(!self.is_full())
    }

    fn context_break(&mut self, _: &Searcher) -> Result<bool, Self::Error> {
        self.lines.push("--".to_owned());
        Ok(true)
    }
}
