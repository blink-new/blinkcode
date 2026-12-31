//! Skills and plugins that strangers published, as they are, through the real program.
//!
//! `scripts/real-skills/run.sh` fetches them, says what each should give, and starts these tests as a
//! user without logins. They never run with the other tests: they need the network, and files that
//! nobody here wrote.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_testkit::Reply;
use serde::Deserialize;
use serde_json::{Value, json};
use support::*;
use tokio::{sync::Semaphore, task::JoinSet};

/// What another reader says a skill should give: `scripts/real-skills/expect.py`.
#[derive(Debug, Clone, Deserialize)]
struct Skill {
    from: String,
    called: Option<String>,
    about: String,
    head: Vec<String>,
    broken: Option<String>,
    by_person: bool,
    by_model: bool,
    pieces: Vec<String>,
    files: Vec<String>,
    scripts: Vec<(String, String)>,
    commands: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Plugin {
    from: String,
    /// The name of its marketplace, and where that lies.
    market: String,
    market_folder: PathBuf,
    name: String,
    skills: Vec<PluginSkill>,
    commands: Vec<String>,
    agents: Vec<String>,
    styles: Vec<String>,
    hooks: Vec<String>,
    servers: Vec<String>,
    language_servers: Vec<String>,
    themes: Vec<String>,
    monitors: bool,
    r#mod: bool,
    asks: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct PluginSkill {
    folder: String,
    called: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Expected {
    skills: BTreeMap<String, Skill>,
    plugins: Vec<Plugin>,
}

/// Works, or why not. `None` in a table is a thing the skill doesn't have.
type Mark = Option<Result<(), String>>;

fn folder() -> PathBuf {
    let folder = std::env::var_os("BLINKCODE_REAL").expect("start this with scripts/real-skills/run.sh");
    let who = std::env::var("USER").unwrap_or_default();
    assert_eq!(who, "tester", "files of strangers run only as the user `tester`");
    folder.into()
}

fn expected() -> Expected {
    serde_json::from_slice(&std::fs::read(folder().join("expect.json")).unwrap()).unwrap()
}

/// What doesn't work yet and why: `scripts/real-skills/known.tsv`. Anything else that fails is new, and
/// what works by now has to leave the list.
fn compare_with_known(wrong: &[String], all: impl Fn(&str) -> bool) {
    let known = std::fs::read_to_string(folder().join("known.tsv")).unwrap();
    let known =
        known.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split('\t').next());
    let known: Vec<&str> = known.filter(|name| all(name)).collect();
    let new: Vec<&String> = wrong.iter().filter(|name| !known.contains(&name.as_str())).collect();
    let fixed: Vec<&&str> = known.iter().filter(|name| !wrong.iter().any(|wrong| wrong == *name)).collect();
    assert!(new.is_empty(), "these don't work any more, or never did: {new:?}");
    assert!(fixed.is_empty(), "these work now, take them out of known.tsv: {fixed:?}");
}

/// A model that reads ten million tokens, so that no description is cut for want of room.
async fn stage() -> Stage {
    let stage = Stage::new([]).await;
    let row = json!({"id": MODEL, "type": "language", "context_window": 10_000_000, "max_tokens": 8_000,
        "modalities": {"input": ["text"]}, "supported_parameters": ["tools"],
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                   {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row]})));
    // The list of models is kept from here on. A first start would guess the size of the window.
    stage.run(&["models"]).await;
    stage
}

/// Hooks and servers run outside the sandbox, and nobody here has read what those of strangers do.
/// So they are off wherever a session runs.
async fn session(stage: &Stage, args: &[&str]) -> Ended {
    let off = json!({"disableAllHooks": true, "enabled": {"mcpServers": {"*": false}}}).to_string();
    stage.run(&[args, &["--settings", &off]].concat()).await
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let done = std::process::Command::new("cp").arg("-a").args([from, to]).status().unwrap();
    assert!(done.success(), "{}", from.display());
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the first request says about each skill: its name and its description.
fn list_in(request: &Value) -> BTreeMap<String, String> {
    let messages = request["messages"].as_array().unwrap();
    let text = messages.iter().map(text_of).find(|text| text.contains("<skills>"));
    let text = text.unwrap_or_default();
    let list = text.split_once("<skills>\n").map(|(_, list)| list).unwrap_or_default();
    let list = list.split_once('\n').map(|(_, list)| list).unwrap_or_default();
    let lines = list.lines().take_while(|line| line.starts_with("- "));
    lines
        .map(|line| line[2..].split_once(": ").unwrap_or((&line[2..], "")))
        .map(|(name, about)| (name.to_owned(), flat(about)))
        .collect()
}

/// The first part of a text that didn't arrive, in its order.
fn missing(pieces: &[String], sent: &str) -> Option<String> {
    let mut rest = sent;
    for piece in pieces {
        let Some(at) = rest.find(piece.as_str()) else {
            return Some(piece.chars().take(90).collect());
        };
        rest = &rest[at + piece.len()..];
    }
    None
}

/// Puts skills into one place, as people do it. Gives back the folder they lie in.
fn put(stage: &Stage, place: &str, names: &[&String]) {
    let from = folder().join("skills");
    let path = place.rsplit(' ').next().unwrap();
    let to = match path.strip_prefix("~/") {
        Some(path) => stage.home.path().join(path),
        None => stage.project.path().join(path),
    };
    let real = if place.starts_with("a link") { stage.home.path().join("kept") } else { to.clone() };
    std::fs::create_dir_all(&real).unwrap();
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    if real != to {
        std::os::unix::fs::symlink(&real, &to).unwrap();
    }
    for name in names {
        if place.starts_with("links") {
            std::os::unix::fs::symlink(from.join(name), real.join(name)).unwrap();
        } else {
            // Only this file matters here, and there are gigabytes of the others.
            std::fs::create_dir_all(real.join(name)).unwrap();
            std::fs::copy(from.join(name).join("SKILL.md"), real.join(name).join("SKILL.md")).unwrap();
        }
    }
}

/// What is wrong with how a skill is offered, given all that is.
fn offered_wrongly(name: &str, skill: &Skill, list: &BTreeMap<String, String>) -> Option<String> {
    let called = skill.called.as_deref().unwrap_or(name);
    let own = |listed: &str| listed.rsplit(':').next().is_some_and(|own| own == name || own == called);
    let about = list.iter().find(|(listed, _)| own(listed)).map(|(_, about)| about);
    let Some(about) = about.filter(|_| skill.by_model) else {
        return (about.is_some() != skill.by_model).then(|| "not offered as its head says".into());
    };
    // Shortened is fine, another text isn't.
    let start = about.trim_end_matches('…');
    let same = flat(&skill.about).starts_with(start) && (start.len() >= 50 || start == flat(&skill.about));
    (!same).then(|| format!("another description: {about:.80?} for {:.80?}", skill.about))
}

/// Every place people put skills, eight of them at once: so many descriptions always fit into the list.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the files of strangers"]
async fn each_is_found_where_people_put_it() {
    const PLACES: [&str; 9] = [
        "~/.claude/skills",
        "~/.agents/skills",
        "~/blinkcode/skills",
        ".claude/skills",
        ".agents/skills",
        ".blinkcode/skills",
        "links in ~/.claude/skills",
        "a link for ~/.claude/skills",
        "packages/app/.claude/skills",
    ];
    let skills: Vec<(String, Skill)> = expected().skills.into_iter().collect();
    let mut running = JoinSet::new();
    let at_once = Arc::new(Semaphore::new(std::thread::available_parallelism().map_or(4, |n| n.get()) * 2));
    for place in PLACES {
        for some in skills.chunks(8).map(<[_]>::to_vec) {
            let at_once = Arc::clone(&at_once);
            running.spawn(async move {
                let _turn = at_once.acquire_owned().await.unwrap();
                let stage = stage().await;
                put(&stage, place, &some.iter().map(|(name, _)| name).collect::<Vec<_>>());
                let note = stage.write("packages/app/note.txt", "a note");
                stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": note}))]));
                stage.model.push(Reply::text("Done."));
                let ended = session(&stage, &["-p", "go", "--trust"]).await;
                assert_eq!(ended.code, Some(0), "{}", ended.stderr);
                let list = stage.asked().iter().map(list_in).find(|list| !list.is_empty());
                let list = list.unwrap_or_default();
                let wrong = some.iter().filter_map(|(name, skill)| {
                    Some(format!("{place}\t{name}\t{}", offered_wrongly(name, skill, &list)?))
                });
                wrong.collect::<Vec<_>>()
            });
        }
    }
    let mut wrong: Vec<String> = Vec::new();
    while let Some(some) = running.join_next().await {
        wrong.extend(some.unwrap());
    }
    wrong.sort();
    for place in PLACES {
        let count = wrong.iter().filter(|line| line.starts_with(&format!("{place}\t"))).count();
        println!("{} of {} right in {place}", skills.len() - count, skills.len());
    }
    std::fs::write(std::env::temp_dir().join("real-places.tsv"), wrong.join("\n")).unwrap();
    let mut places: Vec<String> =
        wrong.iter().map(|line| line.split('\t').next().unwrap().to_owned()).collect();
    places.dedup();
    compare_with_known(&places, |name| PLACES.contains(&name));
}

/// What the program says to the person, without what is only true of a scripted model.
fn said(ended: &Ended) -> String {
    let lines = ended.stderr.lines().filter(|line| !line.starts_with("Blink read only 100 of"));
    lines.collect::<Vec<_>>().join(" / ")
}

#[derive(Default)]
struct Row {
    by_name: Mark,
    /// The name in its head, where that is another one.
    by_own_name: Mark,
    by_model: Mark,
    files: Mark,
    scripts: Mark,
    commands: Mark,
    said: String,
}

/// One skill in `~/.claude/skills`: typed by the person, then called by the model.
async fn try_one(name: &str, skill: &Skill) -> Row {
    let from = folder().join("skills").join(name);
    let mut row = Row::default();
    let stage = stage().await;
    let home = stage.home.path().join(".claude/skills").join(name);
    copy(&from, &home);

    // The files it names are read, and its scripts started, as the model would do it.
    let read = |file: &String| ("Read", json!({"file_path": home.join(file)}));
    let start = |(with, script): &(String, String)| {
        let script = home.join(script);
        ("Bash", json!({"command": format!("{with} '{}' --help", script.display()), "timeout": 5_000}))
    };
    let calls: Vec<_> = skill.files.iter().map(read).chain(skill.scripts.iter().map(start)).collect();
    let ids: Vec<String> = (0..calls.len()).map(|number| format!("c{number}")).collect();
    let calls: Vec<_> =
        calls.iter().zip(&ids).map(|((tool, input), id)| (id.as_str(), *tool, input.clone())).collect();
    if !calls.is_empty() {
        stage.model.push(Reply::tool_calls(&calls));
    }
    stage.model.push(Reply::text("Done."));
    stage.model.push(Reply::text("Done."));
    let prompt = if skill.by_person { format!("/{name}") } else { "go".into() };
    let ended = session(&stage, &["-p", &prompt]).await;
    row.said = said(&ended);
    let asked = stage.asked();
    let everything = |request: &Value| {
        let messages = request["messages"].as_array().unwrap();
        messages.iter().map(text_of).collect::<Vec<_>>().join("\n")
    };
    if skill.by_person {
        let sent = asked.iter().map(everything).find(|text| text.contains("<skill name="));
        row.by_name = Some(match sent {
            None => Err(format!("its text wasn't sent: {}", row.said)),
            Some(sent) => {
                missing(&skill.pieces, &sent).map_or(Ok(()), |piece| Err(format!("cut at {piece:?}")))
            }
        });
        if !skill.commands.is_empty() {
            let ran = asked.iter().map(everything).all(|text| !text.contains("can't run commands yet"));
            row.commands = Some(ran.then_some(()).ok_or_else(|| "its commands didn't run".into()));
        }
    }
    let result = |id: &str| {
        let messages = asked.iter().flat_map(|request| request["messages"].as_array().unwrap());
        messages.into_iter().find(|message| message["tool_call_id"] == id).map(text_of)
    };
    let (reads, starts) = ids.split_at(skill.files.len());
    for (file, id) in skill.files.iter().zip(reads) {
        let text = String::from_utf8_lossy(&std::fs::read(from.join(file)).unwrap()).into_owned();
        let first = text.trim_start_matches('\u{feff}').lines().map(str::trim).find(|line| !line.is_empty());
        let first: String = first.unwrap_or_default().chars().take(80).collect();
        let got = result(id).unwrap_or_else(|| "no answer".into());
        let fine = got.contains(&first);
        if row.files.as_ref().is_none_or(Result::is_ok) {
            row.files = Some(fine.then_some(()).ok_or_else(|| format!("{file}: {got:.120}")));
        }
    }
    for ((_, script), id) in skill.scripts.iter().zip(starts) {
        let got = result(id).unwrap_or_else(|| "no answer".into());
        let walls =
            ["Permission denied", "Operation not permitted", "Read-only file system", "can't open file"];
        let started =
            !walls.iter().any(|wall| got.contains(wall)) && got != "no answer" && !got.starts_with("Not ");
        if row.scripts.as_ref().is_none_or(Result::is_ok) {
            row.scripts = Some(started.then_some(()).ok_or_else(|| format!("{script}: {got:.120}")));
        }
    }

    if let Some(called) = skill.called.as_deref().filter(|called| skill.by_person && *called != name) {
        let own = self::stage().await;
        copy(&from, &own.home.path().join(".claude/skills").join(name));
        (0..3).for_each(|_| own.model.push(Reply::text("Done.")));
        session(&own, &["-p", &format!("/{called}")]).await;
        let there = own.asked().iter().any(|request| everything(request).contains("<skill name="));
        row.by_own_name = Some(there.then_some(()).ok_or_else(|| format!("/{called} is only text")));
    }

    if skill.by_model {
        let call = Reply::tool_calls(&[("s1", "Skill", json!({"skill": name}))]);
        let replies = [call, Reply::text("One."), Reply::text("Two."), Reply::text("Three.")];
        let before = stage.asked().len();
        while stage.model.replies_left() > 0 {
            // What the first run left over would answer the second one.
            session(&stage, &["-p", "go"]).await;
        }
        let skip = stage.asked().len().max(before);
        replies.into_iter().for_each(|reply| stage.model.push(reply));
        session(&stage, &["-p", "go"]).await;
        let sent = stage.asked()[skip..].iter().skip(1).map(everything).collect::<Vec<_>>().join("\n");
        row.by_model = Some(missing(&skill.pieces, &sent).map_or(Ok(()), |piece| {
            let answer: String = sent.lines().rev().take(3).collect::<Vec<_>>().join(" / ");
            Err(format!("cut at {piece:?}: {answer:.160}"))
        }));
    }
    row
}

/// `/name` and the model's own call bring the whole text, its files can be read, and its scripts run.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the files of strangers"]
async fn each_gives_its_whole_text_and_its_files() {
    let expected = expected();
    let places = Arc::new(Semaphore::new(std::thread::available_parallelism().map_or(4, |n| n.get()) * 2));
    let mut running = JoinSet::new();
    for (name, skill) in expected.skills.clone() {
        let places = Arc::clone(&places);
        running.spawn(async move {
            let _place = places.acquire_owned().await.unwrap();
            // One that hangs or falls over is a result like any other.
            let (own, of) = (name.clone(), skill.clone());
            let row = tokio::spawn(async move { try_one(&own, &of).await }).await;
            let row = row.unwrap_or_else(|why| {
                let why = why.to_string();
                let late =
                    why.contains("Elapsed").then(|| "a run with -p did not end within 20 s".to_owned());
                Row { by_name: Some(Err(late.unwrap_or(why))), ..Row::default() }
            });
            (name, skill, row)
        });
    }
    let mut rows = Vec::new();
    while let Some(row) = running.join_next().await {
        rows.push(row.unwrap());
    }
    rows.sort_by(|one, other| one.0.cmp(&other.0));
    let mut table =
        vec!["skill\tfrom\t/name\t/own name\tSkill\tfiles\tscripts\tcommands\thead\tyaml\tsaid".to_owned()];
    let mut wrong = Vec::new();
    for (name, skill, row) in &rows {
        let marks = [&row.by_name, &row.by_own_name, &row.by_model, &row.files, &row.scripts, &row.commands];
        if marks.iter().any(|mark| matches!(mark, Some(Err(_)))) {
            wrong.push(name.clone());
        }
        let marks = marks.map(|mark| match mark {
            None => "-".to_owned(),
            Some(Ok(())) => "yes".into(),
            Some(Err(why)) => format!("NO {}", why.replace(['\n', '\t'], " ")),
        });
        let yaml = skill.broken.as_deref().unwrap_or("-");
        let said = row.said.replace('\t', " ");
        table.push(format!(
            "{name}\t{}\t{}\t{}\t{yaml}\t{said}",
            skill.from,
            marks.join("\t"),
            skill.head.join(",")
        ));
    }
    std::fs::write(std::env::temp_dir().join("real-skills.tsv"), table.join("\n")).unwrap();
    println!("{} of {} do everything", rows.len() - wrong.len(), rows.len());
    compare_with_known(&wrong, |name| expected.skills.contains_key(name));
}

/// The last line of a command with `--json`, and the one before it that is about a plugin.
async fn as_json(stage: &Stage, args: &[&str]) -> (Value, Value) {
    let ended = stage.run(&[&["plugin", "--json"], args].concat()).await;
    let lines = ended.lines();
    let about = lines.iter().find(|line| line["type"] == "plugin").cloned().unwrap_or_default();
    (about, lines.last().cloned().unwrap_or_default())
}

fn names(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// What is wrong with one plugin once it is installed. Empty when everything of it is there.
async fn try_plugin(stage: &Stage, plugin: &Plugin) -> Vec<String> {
    let id = format!("{}@{}", plugin.name, plugin.market);
    let (offered, end) = as_json(stage, &["install", &id, "--yes"]).await;
    if end["ok"] != true {
        return vec![format!("not installed: {}", end["message"].as_str().unwrap_or_default())];
    }
    let (shown, _) = as_json(stage, &["show", &id]).await;
    let mut wrong = Vec::new();
    let problems = names(&shown["problems"]).join(" / ");
    let parts = |kind: &str| -> Vec<String> {
        let parts = shown["parts"].as_array().into_iter().flatten();
        let parts = parts.filter(|part| part["kind"] == kind).filter_map(|part| part["name"].as_str());
        let own = |name: &str| name.strip_prefix(&format!("{}:", plugin.name)).unwrap_or(name).to_owned();
        parts.map(own).collect()
    };
    let said = format!("{} {}", offered["notes"], offered["runs"]).to_lowercase();
    let mut compare = |what: &str, wanted: Vec<Vec<&str>>, got: Vec<String>| {
        let lacks: Vec<&str> = wanted
            .iter()
            .filter(|names| !names.iter().any(|name| got.iter().any(|got| got == name)))
            // A moment for hooks that only another program knows.
            .filter(|names| !said.contains(&format!("no event `{}`", names[0].to_lowercase())))
            .map(|names| names[0])
            .collect();
        let more: Vec<&String> =
            got.iter().filter(|got| !wanted.iter().any(|names| names.contains(&got.as_str()))).collect();
        if !lacks.is_empty() {
            wrong.push(format!("{what} missing: {}", lacks.join(", ")));
        }
        if !more.is_empty() {
            wrong.push(format!("{what} it doesn't have: {more:?}"));
        }
    };
    let one =
        |names: &[String]| -> Vec<Vec<String>> { names.iter().map(|name| vec![name.clone()]).collect() };
    let skills: Vec<Vec<String>> = plugin
        .skills
        .iter()
        .map(|skill| [Some(skill.folder.clone()), skill.called.clone()].into_iter().flatten().collect())
        .collect();
    let servers = names(&shown["servers"]).into_iter().map(|line| {
        let line = line.strip_prefix(&format!("{}:", plugin.name)).unwrap_or(&line);
        line.split(": ").next().unwrap_or_default().to_owned()
    });
    let mut hooks: Vec<String> = names(&shown["hooks"])
        .into_iter()
        .map(|line| line.split(": ").next().unwrap_or_default().to_owned())
        .collect();
    hooks.dedup();
    for (what, wanted, got) in [
        ("skills", skills, parts("skills")),
        ("commands", one(&plugin.commands), parts("commands")),
        ("agents", one(&plugin.agents), parts("agents")),
        ("styles", one(&plugin.styles), parts("outputStyles")),
        ("servers", one(&plugin.servers), servers.collect()),
        ("hooks", one(&plugin.hooks), hooks),
    ] {
        compare(what, wanted.iter().map(|names| names.iter().map(String::as_str).collect()).collect(), got);
    }
    // What this version has no place for has to be said when it is installed.
    for (what, there) in [
        ("language server", !plugin.language_servers.is_empty()),
        ("theme", !plugin.themes.is_empty()),
        ("monitor", plugin.monitors),
        ("brings a mod", plugin.r#mod),
        ("settings of its own", !plugin.asks.is_empty()),
    ] {
        if there && !said.contains(what) {
            wrong.push(format!("{what}s left out without a word"));
        }
    }
    if !problems.is_empty() {
        wrong.push(format!("says: {problems}"));
    }
    wrong
}

/// Each plugin is installed from its marketplace with everything it has.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the files of strangers"]
async fn each_plugin_is_installed_with_all_its_parts() {
    let mut markets: BTreeMap<PathBuf, Vec<Plugin>> = BTreeMap::new();
    for plugin in expected().plugins {
        markets.entry(plugin.market_folder.clone()).or_default().push(plugin);
    }
    let mut running = JoinSet::new();
    for (folder, plugins) in markets {
        running.spawn(async move {
            let stage = stage().await;
            let (_, end) = as_json(&stage, &["marketplace", "add", folder.to_str().unwrap()]).await;
            let mut rows = Vec::new();
            for plugin in plugins {
                let wrong = if end["ok"] == true {
                    try_plugin(&stage, &plugin).await
                } else {
                    vec![format!("no marketplace: {}", end["message"].as_str().unwrap_or_default())]
                };
                rows.push((plugin, wrong));
            }
            // All of them at once, in a session.
            stage.model.push(Reply::text("Done."));
            let ended = session(&stage, &["-p", "go"]).await;
            (rows, folder, ended.code, said(&ended))
        });
    }
    let (mut table, mut bad, mut all) = (vec!["plugin\tfrom\twrong".to_owned()], 0, 0);
    while let Some(done) = running.join_next().await {
        let (rows, folder, code, said) = done.unwrap();
        println!(
            "{}: a session ends with {code:?}, and says {} lines",
            folder.display(),
            said.lines().count()
        );
        table.push(format!(
            "SESSION\t{}\t{code:?} {}",
            folder.display(),
            said.trim().replace(['\n', '\t'], " / ")
        ));
        for (plugin, wrong) in rows {
            all += 1;
            bad += usize::from(!wrong.is_empty());
            let wrong =
                if wrong.is_empty() { "-".into() } else { wrong.join("; ").replace(['\n', '\t'], " ") };
            table.push(format!("{}\t{}\t{wrong}", plugin.name, plugin.from));
        }
    }
    std::fs::write(std::env::temp_dir().join("real-plugins.tsv"), table.join("\n")).unwrap();
    println!("{} of {all} plugins are whole", all - bad);
    assert_eq!(bad, 0, "see real-plugins.tsv");
}
