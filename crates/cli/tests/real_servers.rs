//! The MCP servers people really use, through the whole program with a scripted model. They are
//! programs of strangers and need a network, so this runs before each release and never with the other tests: see
//! `scripts/real-servers/run.sh`. `real_servers/servers.toml` has the list and what must come out.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_testkit::Reply;
use serde::Deserialize;
use serde_json::{Value, json};
use support::*;
use tokio::{
    process::{Child, Command},
    sync::Semaphore,
    task::JoinSet,
};

/// Only catches a hang. The first start of a server downloads it.
const PATIENCE: Duration = Duration::from_secs(240);
const SIDE_BY_SIDE: usize = 4;

#[derive(Deserialize)]
struct List {
    server: Vec<Server>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    name: String,
    source: String,
    /// What its documentation prints.
    json: String,
    add: String,
    #[serde(default)]
    put: Vec<(String, String)>,
    /// The name in `json`, when it is another one.
    called: Option<String>,
    /// A server with an address that we start ourselves, and where it listens.
    run: Option<Vec<String>>,
    port: Option<u16>,
    #[serde(default)]
    tools: Vec<String>,
    call: Option<Call>,
    #[serde(default)]
    says: String,
    #[serde(default)]
    picture: bool,
    #[serde(default)]
    prompts: bool,
    resource: Option<String>,
    ends: Ends,
}

#[derive(Clone, Deserialize)]
struct Call {
    tool: String,
    input: Value,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ends {
    /// A tool was called and answered.
    Answers,
    /// Its service turned down a call without an account.
    Refused,
    /// It runs and lists its tools. A call needs an account or a service that isn't here.
    Lists,
    /// It can't start, with anybody.
    Broken,
    NeedsSignIn,
}

/// What was tried, with what went wrong.
type Results = BTreeMap<&'static str, Result<String, String>>;

/// A stage whose home shares the downloads of the others.
async fn stage() -> Stage {
    let stage = Stage::new([]).await;
    let real = PathBuf::from(std::env::var_os("HOME").unwrap());
    for shared in [".npm", ".cache", ".local/share/uv"] {
        let (there, here) = (real.join(shared), stage.home.path().join(shared));
        std::fs::create_dir_all(&there).unwrap();
        std::fs::create_dir_all(here.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(there, here).unwrap();
    }
    stage.write("a.txt", "one apple\n");
    let git = "git init -q && git add a.txt && \
               git -c user.name=t -c user.email=t@example.com commit -qm 'the first apple'";
    assert!(
        Command::new("sh")
            .args(["-c", git])
            .current_dir(stage.project.path())
            .status()
            .await
            .unwrap()
            .success()
    );
    stage
}

async fn run(stage: &Stage, args: &[&str]) -> Ended {
    let output =
        tokio::time::timeout(PATIENCE, stage.command(args).output()).await.expect("it ends").unwrap();
    Ended {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

impl Server {
    fn filled(&self, text: &str, project: &Path) -> String {
        let text = self.put.iter().fold(text.to_owned(), |text, (old, new)| text.replace(old, new));
        text.replace("{project}", project.to_str().unwrap())
    }

    fn called(&self) -> &str {
        self.called.as_deref().unwrap_or(&self.name)
    }

    /// What this program calls a tool of it, as the model saw it.
    fn tool(tool: &str, request: &Value) -> Option<String> {
        // A line break is written `\\n`, and its `n` is no part of the name.
        let all = request.to_string().replace("\\n", " ");
        let mut words = all.split(|letter: char| !(letter.is_ascii_alphanumeric() || "-_".contains(letter)));
        words
            .find(|word| word.starts_with("mcp__") && word.ends_with(&format!("__{tool}")))
            .map(str::to_owned)
    }

    /// One that somebody else would run beside us.
    async fn beside(&self) -> Option<Child> {
        let line = self.run.as_ref()?;
        let port = self.port.unwrap();
        let child = Command::new(&line[0])
            .args(&line[1..])
            .env("PORT", port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let start = Instant::now();
        while tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err() {
            assert!(start.elapsed() < PATIENCE, "{} never listened", self.name);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Some(child)
    }

    /// What `mcp list` says of it.
    async fn listed(&self, stage: &Stage) -> Result<Value, String> {
        let listed = run(stage, &["mcp", "list", "--json"]).await;
        let all: Vec<Value> = serde_json::from_str(&listed.stdout).map_err(|_| listed.stderr)?;
        all.into_iter().next().ok_or_else(|| "it is not in the list".into())
    }

    fn check(&self, server: &Value) -> Result<String, String> {
        let state = server["state"].as_str().unwrap_or_default();
        if self.ends == Ends::NeedsSignIn {
            return if state == "needs_sign_in" {
                Ok("asks for a sign-in".into())
            } else {
                Err(server.to_string())
            };
        }
        if self.ends == Ends::Broken {
            let is_known = state == "failed" && server.to_string().contains(&self.says);
            return if is_known {
                Ok("can't start, and the reason is shown".into())
            } else {
                Err(server.to_string())
            };
        }
        if state != "connected" && state != "ready" {
            return Err(format!("{state}: {}{}", server["reason"], server["last_output"]));
        }
        let tools = server["tools"].as_array().unwrap();
        let has = |name: &&String| tools.iter().any(|tool| tool["original_name"] == name.as_str());
        if let Some(missing) = self.tools.iter().find(|name| !has(name)) {
            let names: Vec<_> = tools.iter().map(|tool| tool["original_name"].as_str().unwrap()).collect();
            return Err(format!("no tool {missing} in {names:?}"));
        }
        if self.prompts && server["prompts"] == 0 {
            return Err("no prompts".into());
        }
        if self.resource.is_some() && server["resources"] == 0 {
            return Err("no resources".into());
        }
        Ok(format!("{} tools", tools.len()))
    }

    /// The replies for one call, with the search for its description when there are many tools.
    fn replies(stage: &Stage, name: &str, input: &Value, is_shown: bool) {
        if !is_shown {
            let search = json!({"query": format!("select:{name}")});
            stage.model.push(Reply::tool_calls(&[("s", "ToolSearch", search)]));
        }
        stage.model.push(Reply::tool_calls(&[("c", name, input.clone())]));
        stage.model.push(Reply::text("Done."));
    }

    /// Whether the result of the last call has what it must.
    fn answered(&self, stage: &Stage) -> Result<String, String> {
        let asked = stage.asked();
        let last = asked.last().ok_or("the model was not asked")?;
        let messages = last["messages"].as_array().unwrap();
        // All that came after the call: a picture may stand in a message of its own, and so does our news.
        let call = messages.iter().rposition(|message| message["role"] == "assistant");
        let recent = &messages[call.map_or(0, |at| at + 1)..];
        let text = recent.iter().map(text_of).collect::<Vec<_>>().join("\n");
        if !text.contains(&self.says) {
            return Err(format!("{:?} is not in: {}", self.says, text.chars().take(600).collect::<String>()));
        }
        if self.picture && !json!(recent).to_string().contains("data:image/") {
            return Err("the picture did not reach the model".into());
        }
        Ok("answered".into())
    }

    async fn try_all(&self) -> Results {
        let mut results = Results::new();
        let mut beside = self.beside().await;

        // The line of its documentation, for this program.
        let own = stage().await;
        let line = self.filled(&self.add, own.project.path());
        let words: Vec<&str> = line.split_whitespace().skip(1).collect();
        let added = run(&own, &words).await;
        results.insert(
            "add",
            if added.code == Some(0) {
                self.listed(&own).await.and_then(|server| self.check(&server))
            } else {
                Err(added.stderr)
            },
        );

        // Its file, in a project somebody else made.
        let stage = stage().await;
        stage.write(".mcp.json", &self.filled(&self.json, stage.project.path()));
        let go = ["-p", "go", "--trust", "--permission-mode", "bypass"];
        stage.model.push(Reply::text("Hello."));
        let first = run(&stage, &go).await;
        // Whether the model has the description, and whether it knows of the server at all.
        let there = |request: &Value| -> (bool, bool) {
            let Some(tool) = self.tools.first() else { return (true, true) };
            let shown = Self::tool(tool, &request["tools"]).is_some();
            let is_coming = request["messages"].to_string().contains("still starting");
            (shown, is_coming || Self::tool(tool, request).is_some())
        };
        let asked = stage.asked();
        let known = asked.first().map(there).ok_or(first.stderr.clone());
        if self.ends == Ends::NeedsSignIn {
            let is_said = ["requires sign-in", "is starting"].iter().any(|said| first.stderr.contains(said));
            results.insert("file", if is_said { Ok("asks for a sign-in".into()) } else { Err(first.stderr) });
            return results;
        }
        results.insert(
            "file",
            match known {
                Ok((_, true)) => Ok("the model knows of it at once".into()),
                _ => Err(format!("not in the first request: {}", first.stderr)),
            },
        );

        if self.ends == Ends::Broken {
            let is_said = first.stderr.contains("couldn't start") || first.stderr.contains("is starting");
            results
                .insert("file", if is_said { Ok("named with its reason".into()) } else { Err(first.stderr) });
            return results;
        }
        let Some(Call { tool, input }) = &self.call else { return results };
        let input: Value =
            serde_json::from_str(&self.filled(&input.to_string(), stage.project.path())).unwrap();
        // The model looks for a server that is on its way, and sees what its tools are called.
        stage.model.push(Reply::tool_calls(&[("s", "ToolSearch", json!({"query": tool}))]));
        // It goes on waiting for one that downloads itself first.
        let search = || Reply::tool_calls(&[("s", "ToolSearch", json!({"query": tool}))]);
        stage.model.answer_to("ToolSearch again", search());
        stage.model.push(Reply::text("Seen."));
        let ended = run(&stage, &go).await;
        let seen = stage.asked().pop().unwrap();
        let Some(name) = Self::tool(tool, &seen) else {
            let last = seen["messages"].as_array().and_then(|all| all.last()).map(text_of);
            let why = format!("its tools never came: {}{}", last.unwrap_or_default(), ended.stderr);
            results.insert("call", Err(why));
            return results;
        };
        let is_shown = there(&stage.asked()[stage.asked().len() - 2]).0;
        Self::replies(&stage, &name, &input, is_shown);
        run(&stage, &go).await;
        results.insert("call", self.answered(&stage));

        if let Some(resource) = &self.resource {
            stage.model.push(Reply::text("Seen."));
            let prompt = format!("look at @{}:{resource}", self.called());
            let ended = run(&stage, &["-p", &prompt, "--trust"]).await;
            let request = stage.asked().last().unwrap()["messages"].to_string();
            let is_there =
                ended.code == Some(0) && request.len() > 2_000 && request.contains(resource.as_str());
            results.insert("resource", if is_there { Ok("attached".into()) } else { Err(ended.stderr) });
        }
        results.insert("back", self.comes_back(&stage, &name, &input, is_shown, &mut beside).await);
        results.insert("off", self.is_off(&stage, &go, &there).await);
        results
    }

    /// Its process is killed between two prompts, and the next call is answered.
    async fn comes_back(
        &self,
        stage: &Stage,
        name: &str,
        input: &Value,
        is_shown: bool,
        beside: &mut Option<Child>,
    ) -> Result<String, String> {
        let is_program = !self.json.contains("\"url\"");
        if !is_program && beside.is_none() {
            return Ok("not ours to kill".into());
        }
        let mut child = stage
            .command(&[
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--trust",
                "--permission-mode",
                "bypass",
            ])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut talk = Talk::with(&mut child);
        Self::replies(stage, name, input, is_shown);
        talk.say(&said("go")).await;
        until(&mut talk, "result").await?;
        self.answered(stage)?;
        match beside {
            Some(running) => {
                kill(&below(running.id().unwrap()));
                running.kill().await.unwrap();
                *beside = self.beside().await;
            }
            None => {
                let programs = below(child.id().unwrap());
                if programs.is_empty() {
                    return Err("it has no process".into());
                }
                kill(&programs);
            }
        }
        // Loaded already.
        Self::replies(stage, name, input, true);
        talk.say(&said("again")).await;
        until(&mut talk, "result").await?;
        let answer = self.answered(stage);
        let ends = async {
            talk.finish().await;
            child.wait().await
        };
        tokio::time::timeout(PATIENCE, ends).await.map_err(|_| "it does not end")?.unwrap();
        answer
    }

    async fn is_off(
        &self,
        stage: &Stage,
        go: &[&str],
        there: &impl Fn(&Value) -> (bool, bool),
    ) -> Result<String, String> {
        let settings = stage.home.path().join("blinkcode/settings.json");
        for (switch, must_be_there) in [("off", false), ("on", true)] {
            std::fs::write(
                &settings,
                json!({"enabled": {"mcpServers": {self.called(): switch}}}).to_string(),
            )
            .unwrap();
            stage.model.push(Reply::text("Hello."));
            let ended = run(stage, go).await;
            if ended.code != Some(0) || there(stage.asked().last().unwrap()).1 != must_be_there {
                return Err(format!("switched {switch}, and it is not: {}", ended.stderr));
            }
        }
        Ok("off and on".into())
    }
}

async fn until(talk: &mut Talk, kind: &str) -> Result<(), String> {
    tokio::time::timeout(PATIENCE, talk.until_any(kind))
        .await
        .map(drop)
        .map_err(|_| format!("no {kind} came"))
}

/// Every process under this one.
fn below(top: u32) -> Vec<u32> {
    let mut parents = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(id) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
        let parent =
            stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(1)?.parse::<u32>().ok());
        parents.extend(parent.map(|parent| (id, parent)));
    }
    let mut found = vec![top];
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        found.extend(parents.iter().filter(|(_, of)| *of == parent).map(|(id, _)| *id));
        at += 1;
    }
    found.split_off(1)
}

fn kill(processes: &[u32]) {
    let ids: Vec<String> = processes.iter().map(u32::to_string).collect();
    std::process::Command::new("kill").arg("-9").args(&ids).stderr(Stdio::null()).status().unwrap();
    // A large one takes a moment. Its pipes close with its last thread, and it waits for its parent
    // to notice after that.
    let is_there = |id: &String| {
        let threads = std::fs::read_dir(format!("/proc/{id}/task")).into_iter().flatten().flatten();
        let mut states =
            threads.filter_map(|thread| std::fs::read_to_string(thread.path().join("stat")).ok());
        states.any(|stat| {
            stat.rsplit_once(')').is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X']))
        })
    };
    while ids.iter().any(is_there) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "programs of strangers: only with scripts/real-servers/run.sh"]
async fn the_servers_people_use_work() {
    let list: List = toml::from_str(include_str!("real_servers/servers.toml")).unwrap();
    let only = std::env::var("ONLY").unwrap_or_default();
    let only: Vec<&str> = only.split(',').filter(|name| !name.is_empty()).collect();
    let places = Arc::new(Semaphore::new(SIDE_BY_SIDE));
    let mut running = JoinSet::new();
    for server in list.server.into_iter().filter(|server| only.is_empty() || only.contains(&&*server.name)) {
        let places = Arc::clone(&places);
        running.spawn(async move {
            let _place = places.acquire().await.unwrap();
            let start = Instant::now();
            // One that never listens breaks off its own trial and not that of the others.
            let tried = server.clone();
            let results = tokio::spawn(async move { tried.try_all().await }).await;
            let results = results
                .unwrap_or_else(|error| Results::from([("tried", Err(format!("it broke off: {error}")))]));
            eprintln!("{} after {:.0} s", server.name, start.elapsed().as_secs_f32());
            (server, results)
        });
    }
    let mut all = running.join_all().await;
    all.sort_by(|(one, _), (other, _)| one.name.cmp(&other.name));
    let table: Vec<Value> = all
        .iter()
        .map(|(server, results)| {
            let steps = results.iter().map(|(step, result)| {
                let (is_good, said) = match result {
                    Ok(said) => (true, said),
                    Err(said) => (false, said),
                };
                ((*step).to_owned(), json!({"good": is_good, "said": said}))
            });
            json!({"name": server.name, "source": server.source, "steps": steps.collect::<serde_json::Map<_, _>>()})
        })
        .collect();
    if let Some(file) = std::env::var_os("RESULTS") {
        std::fs::write(file, serde_json::to_string_pretty(&table).unwrap()).unwrap();
    }
    let wrong: Vec<String> = all
        .iter()
        .flat_map(|(server, results)| {
            let bad = results.iter().filter_map(|(step, result)| Some((step, result.as_ref().err()?)));
            bad.map(|(step, why)| {
                format!("{} {step}: {}", server.name, why.chars().take(700).collect::<String>())
            })
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {} steps failed:\n{}", wrong.len(), all.len(), wrong.join("\n"));
}
