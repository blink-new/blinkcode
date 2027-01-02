//! `blinkcode import`: brings over what OpenCode and Codex are set up with and we can't read in
//! place. Everything is shown line by line first, and nothing is written before a yes.

mod codex;
mod opencode;
mod rules;

use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
};

use blinkcode_config::{Config, Edit, Level, Options, Paths, clean, has_secret, hide_secrets};
use blinkcode_mcp::{Found, Imported, Places, Scope, find_foreign};
use blinkcode_models::{Catalog, Endpoint};
use blinkcode_protocol::away;
use serde_json::{Map, Value, json};

use crate::{
    account::{self, Failure},
    blink_key,
    exit::Exit,
    interactive::look,
    out,
    servers::ServerFiles,
};

#[derive(clap::Args)]
pub struct Arguments {
    /// Only what this one is set up with
    #[arg(value_enum, value_name = "PROGRAM")]
    from: Option<Tool>,
    /// Write without asking
    #[arg(long, short = 'y', conflicts_with = "dry_run")]
    yes: bool,
    /// Only show what would be written
    #[arg(long)]
    dry_run: bool,
    /// Whoever asked goes on with a session afterwards.
    #[arg(skip)]
    in_a_session: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Tool {
    Opencode,
    Codex,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Opencode => "OpenCode",
            Self::Codex => "Codex",
        }
    }
}

/// One thing of another program, and what becomes of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// Its key there, such as `permissions`.
    pub from: String,
    /// What it becomes here, or why it has no equal.
    pub says: String,
    pub does: Does,
    /// It would allow more here than there.
    pub is_wider: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    Nothing,
    /// It is so here already, whoever has set it.
    IsSo,
    Edits(Vec<Edit>),
    /// A settings file of its own.
    File {
        path: PathBuf,
        content: Value,
    },
}

impl Step {
    fn becomes(from: impl Into<String>, says: impl Into<String>, edits: Vec<Edit>) -> Self {
        Self { from: from.into(), says: says.into(), does: Does::Edits(edits), is_wider: false }
    }

    fn set(from: impl Into<String>, path: &[&str], value: impl Into<Value>) -> Self {
        let value = value.into();
        let says = format!("{} {}", path.join("."), short(&value));
        Self::becomes(from, says, vec![Edit::Set(owned(path), value)])
    }

    fn no_equal(from: impl Into<String>, why: impl Into<String>) -> Self {
        Self { from: from.into(), says: why.into(), does: Does::Nothing, is_wider: false }
    }

    /// Something that protected the person there and doesn't here.
    fn lost(from: impl Into<String>, why: impl Into<String>) -> Self {
        Self { is_wider: true, ..Self::no_equal(from, why) }
    }
}

/// What a reader of one file has to know.
struct Around<'a> {
    config: &'a Config,
    level: Level,
    /// Names of the MCP servers in the same file, for the names of their tools.
    servers: Vec<String>,
    /// The models that Blink has for this person. None when nobody is signed in.
    at_blink: &'a [String],
}

impl Around<'_> {
    /// Settings that name a program or an address have to be the person's own.
    fn is_own(&self) -> bool {
        self.level == Level::User
    }
}

/// A file of another program that is there.
struct Source {
    tool: Tool,
    file: PathBuf,
    level: Level,
    form: Form,
}

impl Source {
    fn title(&self) -> String {
        format!("{}, {}", self.tool.name(), clean(&self.file.display().to_string()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    OpenCode,
    /// The screen of OpenCode has a file of its own.
    OpenCodeScreen,
    Codex,
    CodexProfile,
}

fn owned(path: &[&str]) -> Vec<String> {
    path.iter().map(|part| (*part).to_owned()).collect()
}

/// A value on one line, without a key.
fn short(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    };
    let text = hide_secrets(&text);
    if text.chars().count() > 90 { format!("{}…", text.chars().take(90).collect::<String>()) } else { text }
}

/// `{env:NAME}` becomes `${NAME}`. What a file holds can't be filled in here.
fn with_variables(text: &str) -> Result<String, String> {
    if text.contains("{file:") {
        return Err("it reads a file when it starts, which settings can't do here".into());
    }
    Ok(text.replace("{env:", "${"))
}

/// The files of both programs, the person's before the project's, so that the closer one counts.
fn sources(config: &Config, only: Option<Tool>) -> Vec<Source> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let Some(home) = config.paths().home.clone() else { return Vec::new() };
    let opencode = var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("opencode");
    let codex = var("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    let mut all = Vec::new();
    let mut add = |tool, file: PathBuf, level, form| {
        if only.is_none_or(|only| only == tool) && file.is_file() {
            all.push(Source { tool, file, level, form });
        }
    };
    let both = |folder: &Path| ["opencode.json", "opencode.jsonc"].map(|name| folder.join(name));
    for file in both(&opencode) {
        add(Tool::Opencode, file, Level::User, Form::OpenCode);
    }
    add(Tool::Opencode, opencode.join("cli.json"), Level::User, Form::OpenCodeScreen);
    add(Tool::Codex, codex.join("config.toml"), Level::User, Form::Codex);
    let mut profiles: Vec<PathBuf> = std::fs::read_dir(&codex)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(".config.toml")))
        .collect();
    profiles.sort();
    for file in profiles {
        add(Tool::Codex, file, Level::User, Form::CodexProfile);
    }
    for folder in project_folders(config, &home) {
        for file in both(&folder).into_iter().chain(both(&folder.join(".opencode"))) {
            if may_look(config, &file) {
                add(Tool::Opencode, file, Level::ProjectLocal, Form::OpenCode);
            }
        }
        let file = folder.join(".codex/config.toml");
        if may_look(config, &file) {
            add(Tool::Codex, file, Level::ProjectLocal, Form::Codex);
        }
    }
    all
}

/// To look at what a project links to another computer is to go there, so that waits for the yes to the folder.
fn may_look(config: &Config, path: &Path) -> bool {
    config.trust().has_a_yes() || away(path).is_none()
}

/// The folders of the project. Started in the home folder, its files are the person's. It can have two names: by a link,
/// or a short one on Windows.
fn project_folders(config: &Config, home: &Path) -> Vec<PathBuf> {
    let real = |folder: &Path| folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    let real_home = real(home);
    config.project().folders().into_iter().filter(|folder| real(folder) != real_home).collect()
}

/// What of a project is left out because it leads to another computer. A folder that does is named once.
fn left_away(config: &Config, only: Option<Tool>) -> Vec<String> {
    let Some(home) = &config.paths().home else { return Vec::new() };
    let mut all = Vec::new();
    for folder in project_folders(config, home) {
        for (tool, inside, names) in [
            (Tool::Opencode, "", &["opencode.json", "opencode.jsonc"][..]),
            (Tool::Opencode, ".opencode", &["opencode.json", "opencode.jsonc"]),
            (Tool::Codex, ".codex", &["config.toml"]),
        ] {
            if only.is_some_and(|only| only != tool) {
                continue;
            }
            let inside = folder.join(inside);
            let files = names.iter().map(|name| inside.join(name));
            let links = if may_look(config, &inside) { files.collect() } else { vec![inside.clone()] };
            for link in links.into_iter().filter(|link| !may_look(config, link)) {
                let there = away(&link).unwrap_or_default();
                all.push(clean(&format!(
                    "{}'s {} leads to another computer, {}. Trust this folder to bring it over.",
                    tool.name(),
                    link.strip_prefix(&folder).unwrap_or(&link).display(),
                    there.display()
                )));
            }
        }
    }
    all
}

/// What a file says, or why it can't be read. Half a file is never used.
fn read(source: &Source) -> Result<Map<String, Value>, String> {
    let text = std::fs::read_to_string(&source.file).map_err(|error| error.to_string())?;
    let root = match source.form {
        Form::Codex | Form::CodexProfile => {
            toml::from_str(&text).map_err(|error| error.to_string().trim().replace('\n', " "))?
        }
        Form::OpenCode | Form::OpenCodeScreen => blinkcode_config::read_json(&text)?,
    };
    match root {
        Value::Object(root) => Ok(root),
        _ => Err("it holds no settings".into()),
    }
}

/// What Blink answers with, as this program knows it without asking anybody.
fn models_at_blink(config: &Config) -> Vec<String> {
    let is_signed_in = blink_key::chosen(config, None).is_ok();
    let list = || Catalog::new(&Endpoint::blink().id, Some(config.paths().data.join("cache"))).list();
    if is_signed_in { list().into_iter().map(|model| model.id.clone()).collect() } else { Vec::new() }
}

fn steps(source: &Source, root: &Map<String, Value>, config: &Config, at_blink: &[String]) -> Vec<Step> {
    let servers = match source.form {
        Form::Codex => root.get("mcp_servers"),
        _ => root.get("mcp").map(|mcp| mcp.get("servers").unwrap_or(mcp)),
    };
    let servers =
        servers.and_then(Value::as_object).map(|all| all.keys().cloned().collect()).unwrap_or_default();
    let around = Around { config, level: source.level, servers, at_blink };
    match source.form {
        Form::OpenCode => opencode::steps(root, &around),
        Form::OpenCodeScreen => opencode::screen(root),
        Form::Codex => codex::steps(root, &around),
        Form::CodexProfile => codex::profile(&source.file, root, &around),
    }
}

/// What a step still has to do here.
enum State {
    New,
    There,
    /// The person has set something else here, and that stays.
    Other(String),
}

fn state(config: &Config, level: Level, does: &Does) -> State {
    let edits = match does {
        Does::Nothing => return State::New,
        Does::IsSo => return State::There,
        Does::File { path, content } => {
            if std::fs::symlink_metadata(path).is_err() {
                return State::New;
            }
            let there = std::fs::read_to_string(path).ok();
            return match there.map(|text| serde_json::from_str::<Value>(&text).ok()) {
                None => State::Other(path.display().to_string()),
                Some(there) if there.as_ref() == Some(content) => State::There,
                Some(_) => State::Other(path.display().to_string()),
            };
        }
        Does::Edits(edits) => edits,
    };
    let mut is_new = false;
    for edit in edits {
        let (Edit::Set(path, value) | Edit::Add(path, value)) = edit else { continue };
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        let there = config.explain_at(&keys).into_iter().find(|found| found.origin.level == level);
        match (edit, there) {
            (_, None) => is_new = true,
            (Edit::Add(..), Some(there)) => {
                is_new |= !there.value.as_array().is_some_and(|all| all.contains(value));
            }
            (_, Some(there)) if is_same(&there.value, value) => {}
            (_, Some(there)) => return State::Other(short(&there.value)),
        }
    }
    if is_new { State::New } else { State::There }
}

/// `2` and `2.0` are one number.
fn is_same(one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Number(one), Value::Number(other)) => one.as_f64() == other.as_f64(),
        (Value::Object(one), Value::Object(other)) => {
            one.len() == other.len()
                && one.iter().all(|(key, value)| other.get(key).is_some_and(|there| is_same(value, there)))
        }
        (one, other) => one == other,
    }
}

pub fn run(arguments: Arguments) -> Exit {
    account::run_with(
        || Ok(Config::load(Options::new(Paths::from_env()?, std::env::current_dir()?))?),
        |config| async move { import(config, &arguments).await },
    )
}

/// `/import`: the same with the terminal of a session. The person goes back when they have read what it says.
pub fn in_a_session(folder: &Path) {
    let arguments = Arguments { from: None, yes: false, dry_run: false, in_a_session: true };
    account::run_with(
        || Ok(Config::load(Options::new(Paths::from_env()?, folder))?),
        |config| async move { import(config, &arguments).await },
    );
    // Without an answer there is nobody to wait for.
    let _ = out::ask("Press enter to go back to your session ");
}

async fn import(config: Config, arguments: &Arguments) -> Result<Exit, Failure> {
    let found = sources(&config, arguments.from);
    if arguments.from.is_none() {
        about_claude(&config);
    }
    let left = left_away(&config, arguments.from);
    left.iter().for_each(|line| out::folded(line));
    if found.is_empty() {
        if left.is_empty() {
            out::folded("OpenCode and Codex have no settings here.");
        }
        return Ok(Exit::Done);
    }
    out::folded("+ can come over   = is here already   - has no place here");
    let mut writes: Vec<(Level, Step)> = Vec::new();
    // What a project's files loosen, until the person says that they trust it.
    let mut chosen_there: Vec<(&Source, Step)> = Vec::new();
    let mut has_broken = false;
    let at_blink = models_at_blink(&config);
    let files = ServerFiles::new(config.clone());
    let (mut server_lines, mut new_servers) = about_servers(&files, &servers(&config, arguments.from));
    for source in &found {
        out::folded(&source.title());
        let root = match read(source) {
            Ok(root) => root,
            Err(why) => {
                has_broken = true;
                out::folded(&clean(&format!("  Skipped this file because it couldn't be read: {why}")));
                continue;
            }
        };
        for step in steps(source, &root, &config, &at_blink) {
            let is_new =
                step.does != Does::Nothing && matches!(state(&config, source.level, &step.does), State::New);
            if is_new && loosens(&config, source.level, &step.does) {
                chosen_there.push((source, step));
                continue;
            }
            show(&config, source.level, &step);
            if is_new {
                writes.push((source.level, step));
            }
        }
        for about in server_lines.extract_if(.., |about| about.file == source.file) {
            out::folded(&about.line);
        }
    }
    // Of files that hold nothing else for us.
    while let Some(ServerLine { file, tool, .. }) = server_lines.first().cloned() {
        out::folded(&format!("{tool}, {}", clean(&file.display().to_string())));
        server_lines.extract_if(.., |about| about.file == file).for_each(|about| out::folded(&about.line));
    }
    remember(&config, &found);
    let left_out = if arguments.yes { std::mem::take(&mut chosen_there).len() } else { 0 };
    if left_out > 0 {
        out::folded(&format!(
            "Skipped {left_out} project settings that grant permissions because you haven't trusted this folder. Run `blinkcode import` without --yes to review them."
        ));
    }
    show_chosen_there(&config, &chosen_there);
    writes.extend(chosen_there.into_iter().map(|(source, step)| (source.level, step)));
    let count = writes.len() + new_servers.len();
    if count == 0 {
        out::folded(if left_out > 0 { "Nothing else to import" } else { "Nothing new to import" });
        return Ok(if has_broken { Exit::Failed } else { Exit::Done });
    }
    if arguments.dry_run {
        out::folded("Nothing was changed.");
        return Ok(Exit::Done);
    }
    if !arguments.yes {
        if !std::io::stdin().is_terminal() {
            return Err(Failure::new(
                "Import requires confirmation. Use --yes to import without asking.",
                Exit::Usage,
            ));
        }
        let settings = match writes.len() {
            1 => "the setting".to_owned(),
            many => format!("the {many} settings"),
        };
        if !writes.is_empty() && !out::ask(&format!("Bring over {settings} marked with +? [y/N] "))? {
            writes.clear();
        }
        new_servers = choose(new_servers)?;
        if writes.is_empty() && new_servers.is_empty() {
            out::folded("Nothing was changed.");
            return Ok(Exit::Done);
        }
    }
    let keys = crate::servers::keys::keys(&config);
    write(config, writes)?;
    let results = blinkcode_mcp::import(&*files, &keys, &new_servers).await;
    for (server, result) in new_servers.iter().zip(results) {
        if let Imported::Skipped { reason } = result {
            out::note(&format!("The server {} was left out: {reason}.", server.name));
        }
    }
    out::folded("Done. Your files there are as they were.");
    if arguments.in_a_session {
        out::folded("It counts from your next session. /new starts one.");
    }
    Ok(if has_broken { Exit::Failed } else { Exit::Done })
}

/// Which of the servers somebody wants. Each can bring a program, and few people want all of them everywhere.
fn choose(servers: Vec<Found>) -> Result<Vec<Found>, Failure> {
    match &servers[..] {
        [] => return Ok(servers),
        [one] => {
            let question = format!("Bring over the MCP server {}? [y/N] ", clean(&one.name));
            return Ok(if out::ask(&question)? { servers } else { Vec::new() });
        }
        _ => {}
    }
    let question =
        format!("Which of the {} MCP servers? Type their names, or all. Enter for none: ", servers.len());
    loop {
        match chosen(&servers, &out::answer(&question)?) {
            Ok(chosen) => return Ok(chosen),
            Err(unknown) => out::note(&format!("There is no {} marked with +.", clean(&unknown))),
        }
    }
}

/// `tides, maps` or `tides maps`. Fails with the first name that nobody knows.
fn chosen(servers: &[Found], answer: &str) -> Result<Vec<Found>, String> {
    let words = || answer.split([' ', ',']).filter(|word| !word.is_empty());
    let named = |name: &str| servers.iter().find(|server| server.name.eq_ignore_ascii_case(name));
    match answer.to_lowercase().as_str() {
        "all" if named("all").is_none() => return Ok(servers.to_vec()),
        "n" | "no" | "none" if named(answer).is_none() => return Ok(Vec::new()),
        _ => {}
    }
    let mut chosen: Vec<Found> = Vec::new();
    for word in words() {
        let server = named(word).ok_or(word)?;
        if !chosen.iter().any(|there| there.name == server.name) {
            chosen.push(server.clone());
        }
    }
    Ok(chosen)
}

/// Its files need no import, and somebody who has them asks about them.
fn about_claude(config: &Config) {
    let of_person = config.paths().home.iter().map(|home| home.join(".claude")).any(|folder| folder.is_dir());
    let of_project = config.project().root.join(".claude");
    if !of_person && !(may_look(config, &of_project) && of_project.is_dir()) {
        return;
    }
    out::folded(if config.settings().claude_files == Some(false) {
        "Claude Code: nothing of it is read, because `claudeFiles` is off in your settings"
    } else {
        "Claude Code: its instructions, skills, agents, hooks and rules already work here. Its model doesn't come over, and its MCP servers do with `blinkcode mcp import`"
    });
}

/// Whether whoever wrote the project would allow something here that the person hasn't allowed. What
/// the import writes counts as the person's own, so nobody asks about trust afterwards.
fn loosens(config: &Config, level: Level, does: &Does) -> bool {
    if level == Level::User || config.trust().trusted {
        return false;
    }
    match does {
        Does::Nothing | Does::IsSo => false,
        Does::Edits(edits) => edits.iter().any(|edit| config.needs_trust(edit)),
        Does::File { .. } => true,
    }
}

/// These stand together, right above the question.
fn show_chosen_there(config: &Config, steps: &[(&Source, Step)]) {
    if steps.is_empty() {
        return;
    }
    out::folded("From this project's own files. Whoever wrote the project chose these:");
    let mut file = None;
    for (source, step) in steps {
        if file != Some(&source.file) {
            out::folded(&source.title());
            file = Some(&source.file);
        }
        show(config, source.level, step);
    }
}

/// These files may come from strangers, and a terminal obeys what it is sent.
fn show(config: &Config, level: Level, step: &Step) {
    let (mark, more) = match (&step.does, state(config, level, &step.does)) {
        (Does::Nothing, _) => ('-', String::new()),
        (Does::IsSo, _) => ('=', String::new()),
        (_, State::New) => ('+', String::new()),
        (_, State::There) => ('=', " (there already)".into()),
        (_, State::Other(own)) => ('=', format!(" (you have {own} here, and that stays)")),
    };
    // A setting with the same name in both has it once: `model: openai/gpt-6.3-astra`.
    let says =
        step.says.strip_prefix(&*step.from).and_then(|rest| rest.strip_prefix(' ')).unwrap_or(&step.says);
    out::folded(&clean(&format!("  {mark} {}: {says}{more}", step.from)));
    if step.is_wider {
        out::folded("    CAREFUL: this allows more here than there.");
    }
}

/// All edits for one file together, so that it is changed once or not at all. Files of their own
/// come last: without the settings they would be half of it.
fn write(mut config: Config, writes: Vec<(Level, Step)>) -> Result<(), Failure> {
    let mut edits: Vec<(Level, Vec<Edit>)> = Vec::new();
    let mut files: Vec<(PathBuf, Value)> = Vec::new();
    for (level, step) in writes {
        match step.does {
            Does::Nothing | Does::IsSo => {}
            Does::File { path, content } => files.push((path, content)),
            Does::Edits(new) => match edits.iter_mut().find(|(there, _)| *there == level) {
                Some((_, all)) => all.extend(new),
                None => edits.push((level, new)),
            },
        }
    }
    for (level, edits) in edits {
        config = config.write(level, &edits)?;
        if let Some(file) = config.file_of(level) {
            out::line(&format!("Written to {}.", file.display()));
        }
    }
    for (path, content) in files {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Never over a file that has come there meanwhile.
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        file.write_all(format!("{}\n", serde_json::to_string_pretty(&content)?).as_bytes())?;
        out::line(&format!("Written to {}.", path.display()));
    }
    Ok(())
}

fn servers(config: &Config, only: Option<Tool>) -> Vec<Found> {
    let Some(home) = config.paths().home.clone() else { return Vec::new() };
    let places = Places::new(&home, Some(config.project().root.clone()), |name| std::env::var(name).ok());
    let wanted = |tool: &str| {
        let ours = [Tool::Opencode, Tool::Codex].into_iter().find(|ours| ours.name() == tool);
        ours.is_some_and(|ours| only.is_none_or(|only| only == ours))
    };
    find_foreign(&places).into_iter().filter(|found| wanted(found.tool) && !found.name.is_empty()).collect()
}

/// What happens to a server, to be said below the name of its file.
#[derive(Clone)]
struct ServerLine {
    file: PathBuf,
    tool: &'static str,
    line: String,
}

/// Each server once, whatever number of programs and files have it. Also gives those that aren't here yet
/// and can be.
fn about_servers(files: &ServerFiles, found: &[Found]) -> (Vec<ServerLine>, Vec<Found>) {
    use blinkcode_mcp::Settings;
    let known = files.servers();
    let mut new: Vec<Found> = Vec::new();
    let mut lines: Vec<ServerLine> = Vec::new();
    let mut said: Vec<&str> = Vec::new();
    let mut there: Vec<&Found> = Vec::new();
    for Found { name, .. } in found {
        if said.contains(&&**name) {
            continue;
        }
        said.push(name);
        let all: Vec<&Found> = found.iter().filter(|server| server.name == *name).collect();
        let mut say = |mark: char, of: &[&Found], words: &str| {
            let first = of[0];
            let mut also: Vec<&str> = of.iter().map(|server| server.tool).collect();
            also.retain(|tool| *tool != first.tool);
            also.dedup();
            let also =
                if also.is_empty() { String::new() } else { format!(" (also in {})", also.join(" and ")) };
            let line = clean(&format!("  {mark} MCP server {name}: {words}{also}"));
            lines.push(ServerLine { file: first.file.clone(), tool: first.tool, line });
        };
        if known.iter().any(|entry| entry.name == *name) {
            there.push(all[0]);
            continue;
        }
        let (can, not): (Vec<&Found>, Vec<&Found>) =
            all.into_iter().partition(|server| why_not(server).is_none());
        let Some(first) = can.first() else {
            say('-', &not[..1], &why_not(not[0]).unwrap_or_default());
            continue;
        };
        let (same, others): (Vec<&Found>, Vec<&Found>) =
            can.iter().partition(|server| server.target == first.target);
        say('+', &same, &hide_secrets(&first.target));
        new.push((*first).clone());
        if !others.is_empty() {
            say('-', &others, "another server, and only one can have this name");
        }
    }
    if let Some(first) = there.first() {
        let line = match there.len() {
            1 => clean(&format!("  = MCP server {}: there already", first.name)),
            many => format!("  = {many} MCP servers: there already"),
        };
        lines.push(ServerLine { file: first.file.clone(), tool: first.tool, line });
    }
    (lines, new)
}

/// Why a server can't come over this way.
fn why_not(server: &Found) -> Option<String> {
    if let Some(problem) = &server.problem {
        return Some(problem.clone());
    }
    if has_secret(&server.definition.to_string()) {
        return Some(
            "its entry holds a key, which isn't copied. Put the key in a variable there and write its name"
                .into(),
        );
    }
    // One yes to a whole list is no yes to a program that a stranger may have chosen.
    (server.scope != Scope::User).then(|| {
        format!(
            "a project can't bring a program or an address this way: {}. If you trust it: `blinkcode mcp import {}`",
            hide_secrets(&server.target),
            server.name
        )
    })
}

/// Files that were named once aren't named again, until they change.
const SEEN: &str = "seen-settings.json";

fn mark(source: &Source) -> Option<(String, Value)> {
    let about = std::fs::metadata(&source.file).ok()?;
    let changed = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((source.file.display().to_string(), json!([about.len(), changed])))
}

fn seen(config: &Config) -> Map<String, Value> {
    let text = std::fs::read_to_string(config.paths().data.join(SEEN)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

fn remember(config: &Config, found: &[Source]) {
    let mut all = seen(config);
    all.extend(found.iter().filter_map(mark));
    let file = config.paths().data.join(SEEN);
    // At worst they are named once more.
    let _ = look::replace(&file, &Value::Object(all).to_string());
}

/// Whether somebody opens the screen for the first time on this computer. True only once.
pub fn is_first_start(config: &Config) -> bool {
    const FIRST: &str = "first start";
    let mut all = seen(config);
    if all.contains_key(FIRST) {
        return false;
    }
    all.insert(FIRST.into(), Value::Bool(true));
    look::replace(&config.paths().data.join(SEEN), &Value::Object(all).to_string()).is_ok()
}

/// The programs whose settings we don't read in place.
pub fn tools(config: &Config) -> Vec<&'static str> {
    let mut tools: Vec<_> = sources(config, None).iter().map(|source| source.tool.name()).collect();
    tools.dedup();
    tools
}

/// One line about files we don't read, for `doctor`.
pub fn found(config: &Config) -> Option<String> {
    let found = sources(config, None);
    let mut tools: Vec<&str> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for source in &found {
        if !tools.contains(&source.tool.name()) {
            tools.push(source.tool.name());
        }
        files.push(source.file.display().to_string());
    }
    (!found.is_empty()).then(|| {
        format!(
            "Settings of {} are here and aren't read: {}. `blinkcode import` shows what it can bring over.",
            tools.join(" and "),
            files.join(", ")
        )
    })
}

/// The same for the start of a session, once for each file.
pub fn found_new(config: &Config, may_write: bool) -> Option<String> {
    let all = sources(config, None);
    if all.is_empty() {
        return None;
    }
    let seen = seen(config);
    let is_new = |source: &Source| mark(source).is_some_and(|(file, mark)| seen.get(&file) != Some(&mark));
    if !all.iter().any(is_new) {
        return None;
    }
    if may_write {
        remember(config, &all);
    }
    found(config)
}
