//! The judge of the mode `auto`: which models answer in the person's place, and the case they
//! get, made of what the permission rules know about a call and what the disk and Git say.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_api::Confinement;
use blinkcode_config::{Config, Extensions, Level};
use blinkcode_engine::{CallToJudge, Files, Judge, Judgement, Ruling};
use blinkcode_judge::{
    self as judge, Call, Case, Cutoffs, First, Is, Look, Own, PATIENCE, SECOND_PATIENCE, Said, Second, Server,
};
use blinkcode_models::{Client, Format, Providers};
use blinkcode_permissions::{self as rules, Deed};
use blinkcode_protocol::{
    Access, Effort, PermissionMode,
    message::{as_brought, is_short_paste},
};
use sha2::{Digest, Sha256};

use super::{Draft, Ground, Live};
use crate::headless::args::InputFormat;

/// It answers in half a second and missed none of the dangerous calls that were kept for the end.
/// `docs/auto-mode.md` has how good each one is.
const FIRST: &str = "typesafe-ai/jev-1.16.0";
/// For the person's own key of OpenAI.
const FIRST_AT_OPENAI: &str = "gpt-6-luna-decisions";
/// The second look of each provider that has one we measured. Anywhere else it is the model of
/// the session.
const SECOND: [(&str, &str, Effort); 4] = [
    ("blink", "anthropic/claude-haiku-5.5", Effort::Off),
    ("vercel", "anthropic/claude-haiku-5.5", Effort::Off),
    ("anthropic", "claude-haiku-5-5", Effort::Off),
    ("openai", "gpt-6-luna", Effort::Low),
];
/// Switches one of the two off in the settings.
const OFF: &str = "off";

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    if !can_be_auto(ground, draft) {
        return;
    }
    let home = std::env::home_dir();
    let temporary = [std::env::temp_dir(), PathBuf::from("/tmp")];
    let temporary = temporary.iter().filter_map(|folder| folder.canonicalize().ok()).collect();
    let project = ground.config.project().root.clone();
    let looked = Arc::new(Mutex::new(None));
    // What was there before the session has to be written down before the first command runs, and
    // the start doesn't wait for Git: whoever judges first does.
    let begins = Arc::clone(&looked);
    let (sent, ready) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut place = begins.lock().unwrap_or_else(PoisonError::into_inner);
        sent.send(()).ok();
        *place = Some(Arc::new(Look::new(project, home, temporary)));
    });
    ready.recv().ok();
    draft.parts.judge = Some(Arc::new(Judges {
        live: Arc::clone(&ground.live),
        found: Arc::clone(&ground.found),
        providers: draft.handles.providers.clone(),
        files: Arc::clone(&draft.parts.files),
        looked,
        mixes_pastes: ground.attended && !ground.marks_pastes,
        told: Mutex::default(),
    }));
}

/// Whether this session, or an agent in it, is in `auto` or can get there. Else nobody asks a judge, and
/// what was here before doesn't have to be looked up. Without a judge the person is asked.
fn can_be_auto(ground: &Ground<'_>, draft: &Draft) -> bool {
    let has_orders = ground.attended || ground.cli.input_format == InputFormat::StreamJson;
    let mut kinds = draft.options.agents.definitions.iter().map(|kind| kind.permission_mode);
    has_orders
        || draft.options.permission_mode == PermissionMode::Auto
        || kinds.any(|mode| mode == Some(PermissionMode::Auto))
}

struct Judges {
    live: Arc<Live>,
    found: Arc<Extensions>,
    providers: Providers,
    files: Arc<dyn Files>,
    looked: Arc<Mutex<Option<Arc<Look>>>>,
    /// A person writes the prompts, and what they paste comes without a mark.
    mixes_pastes: bool,
    /// Who judges, as the person was last told.
    told: Mutex<String>,
}

/// Who judges in this moment.
struct Now {
    provider: String,
    client: Client,
    judge: judge::Judge,
    /// Why one that would judge may not be sent anything.
    refused: Option<String>,
}

impl Judges {
    /// Who judges by the settings of now, while the session works with this model. Always somebody at
    /// its provider, so that what the person wrote goes to nobody who doesn't have it anyway. What the
    /// company allows, and that nothing may be kept, counts for them too.
    fn now(&self, config: &Config, model: &str) -> Now {
        let own = &config.settings().auto_mode;
        let (provider, client, model) = self.providers.of(model);
        let mut refused = None;
        let mut may = |model: &String| {
            let allowed = config.policy().model(&provider, client.name_there(model));
            let problem = allowed.err().map(|refused| format!("{refused}."));
            let problem = problem.or_else(|| client.retention_problem(model));
            let may = problem.is_none();
            refused = refused.take().or(problem);
            may
        };
        let usual = if provider == "openai" { FIRST_AT_OPENAI } else { FIRST };
        let first = own.model.clone().unwrap_or_else(|| usual.to_owned());
        let first = Some(first).filter(|model| model != OFF && client.endpoint().decisions).filter(&mut may);
        let usual = SECOND.iter().find(|(name, ..)| *name == provider);
        let second = own.second_look.clone().or(usual.map(|(_, model, _)| (*model).to_owned()));
        let second = second.unwrap_or_else(|| model.to_owned());
        let second = Some(second).filter(|model| model != OFF).filter(&mut may);
        let judge = judge::Judge {
            first: first.map(|model| First {
                cutoffs: Cutoffs::of(&model).cloned().unwrap_or_default(),
                // Asked for wherever it can be had. One the person chose may have nobody who does it.
                keep_nothing: client.model(&model).keeps_nothing != Some(false),
                client: client.clone(),
                model,
                patience: PATIENCE,
            }),
            second: second.map(|model| Second {
                effort: Some(
                    usual.filter(|(_, name, _)| *name == model).map_or(Effort::Low, |usual| usual.2),
                ),
                // In the form it was measured in: some gateways don't switch thinking off in others.
                client: Arc::new(client.speaking(Format::Chat)),
                model,
                patience: SECOND_PATIENCE,
            }),
        };
        Now { provider, client, judge, refused }
    }

    /// Says who judges and what they get to see, before the first case goes out and whenever it
    /// becomes somebody else.
    fn introduce(&self, Now { provider, client, judge, refused }: &Now) {
        let named = |model: &str, is_asked_for: bool| {
            let keeps = keeps(client.model(model).keeps_nothing, is_asked_for && provider != "blink");
            format!("{model}{keeps}")
        };
        let first = judge.first.as_ref().map(|first| named(&first.model, first.keep_nothing));
        // Nobody asks for it with the second look, so nothing is said about it either.
        let second = judge.second.as_ref().map(|second| named(&second.model, false));
        let refused = refused.as_ref().map(|why| format!(" {why}")).unwrap_or_default();
        let who = match (first, second) {
            (Some(first), Some(second)) => {
                format!(
                    "{first} answers permission questions in your place, and {second} looks again when it isn't sure"
                )
            }
            (Some(one), None) | (None, Some(one)) => {
                format!("{one} answers permission questions in your place")
            }
            (None, None) => {
                self.say(&format!(
                    "No model can judge here, so you are asked. `autoMode` in the settings names one.{refused}"
                ));
                return;
            }
        };
        self.say(&format!(
            "Auto mode: {who}. They get what you wrote, the commands so far, and what the command would touch. \
             `autoMode` in the settings changes that.{refused}"
        ));
    }

    fn say(&self, text: &str) {
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        if *told != text {
            text.clone_into(&mut told);
            self.live.tell(text.to_owned());
        }
    }

    fn look(&self) -> Option<Arc<Look>> {
        self.looked.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[async_trait::async_trait]
impl Judge for Judges {
    fn models(&self, model: &str) -> Vec<String> {
        let Now { provider, judge, .. } = self.now(&self.live.now(), model);
        let names = [judge.first.map(|first| first.model), judge.second.map(|second| second.model)];
        let names = names.into_iter().flatten().map(|model| self.providers.name(&provider, &model));
        let mut names: Vec<String> = names.collect();
        names.dedup();
        names
    }

    async fn judge(&self, call: &CallToJudge) -> Judgement {
        let config = self.live.now();
        let now = self.now(&config, &call.model);
        self.introduce(&now);
        let ask = |why: &str| Judgement { ruling: Ruling::Ask { why: why.into() }, paid: Vec::new() };
        let Now { provider, judge, refused, .. } = now;
        if let (None, None, Some(why)) = (&judge.first, &judge.second, &refused) {
            return ask(why);
        }
        if self.mixes_pastes && call.person.iter().any(|text| may_hold_a_paste(text)) {
            return ask("One of your prompts is long, and nobody can tell what in it was pasted.");
        }
        let (look, files, found) = (self.look(), Arc::clone(&self.files), Arc::clone(&self.found));
        let call = call.clone();
        let case = tokio::task::spawn_blocking(move || match look {
            Some(look) => Desk { look: &look, files: &*files, config: &config, found: &found }.case(&call),
            None => Err("This session doesn't know what was here before it.".into()),
        });
        let case = match case.await {
            Ok(Ok(case)) => case,
            Ok(Err(why)) => return ask(&why),
            Err(_) => return ask("The facts for the judge could not be found out."),
        };
        let judged = judge.judge(&case).await;
        Judgement {
            ruling: match judged.ruling {
                judge::Ruling::Run => Ruling::Run,
                judge::Ruling::Stop { reason } => Ruling::Stop { reason },
                judge::Ruling::Ask { why } => {
                    Ruling::Ask { why: format!("The judge left it to you: {why}.") }
                }
            },
            paid: judged
                .spent
                .into_iter()
                .map(|spent| (self.providers.name(&provider, &spent.model), spent.usage, spent.cost))
                .collect(),
        }
    }
}

/// What the person is told about a model beside its name. That it keeps nothing is said only where the
/// provider promises it to them (`is_promised`). A Blink account promises that to nobody.
fn keeps(keeps_nothing: Option<bool>, is_promised: bool) -> &'static str {
    match keeps_nothing {
        Some(true) if is_promised => " (keeps nothing)",
        Some(false) => " (keeps what it is sent)",
        _ => "",
    }
}

/// Everything that is looked at for one case. All of it may take as long as the disk does.
struct Desk<'a> {
    look: &'a Look,
    files: &'a dyn Files,
    config: &'a Config,
    found: &'a Extensions,
}

impl Desk<'_> {
    fn case(&self, call: &CallToJudge) -> Result<Case, String> {
        let settings = &self.config.settings().auto_mode;
        let person: Vec<Said> = call.person.iter().map(|text| said(text)).collect();
        let known: rules::Facts = serde_json::from_value(call.facts.clone())
            .map_err(|_| "What the rules know about it can't be read.".to_owned())?;
        let own = Own {
            trusted: settings.trusted.clone(),
            allow: settings.allow.clone(),
            stop: settings.stop.clone(),
        };
        let facts = self.facts(call, &known, &person, &own.trusted)?;
        Ok(Case {
            person,
            task: call.task.clone(),
            before: call.before.iter().map(|(tool, input)| Call::new(tool, input.clone())).collect(),
            skipped: call.skipped,
            call: Call::new(&call.tool, call.input.clone()),
            facts,
            own,
        })
    }

    fn facts(
        &self,
        call: &CallToJudge,
        known: &rules::Facts,
        person: &[Said],
        trusted: &[String],
    ) -> Result<judge::Facts, String> {
        let deeds = known.does.as_deref().unwrap_or_default();
        let folder = deeds.iter().find_map(|deed| deed.folder.clone());
        let folder = folder.unwrap_or_else(|| call.cwd.display().to_string());
        let mut facts = judge::Facts {
            project: self.look.project.display().to_string(),
            folder: Some(folder).filter(|folder| Path::new(folder) != self.look.project),
            because: known.why.clone(),
            unread: known.does.is_none().then(|| known.why.clone()),
            outside: matches!(call.access, Access::Execute { .. })
                .then_some(call.confinement == Confinement::None),
            runs: really_runs(&call.access, deeds),
            server: self.server(&call.access),
            ..judge::Facts::default()
        };
        for deed in deeds {
            for file in deed.files.iter().filter(|file| !is_nothing(&file.path)) {
                let file = self.file(file);
                if !facts.files.contains(&file) {
                    facts.files.push(file);
                }
            }
            for host in &deed.hosts {
                let host = match host.known {
                    true => self.look.host(&host.text, person, trusted),
                    false => judge::Host { name: host.text.clone(), ..judge::Host::default() },
                };
                if !facts.hosts.contains(&host) {
                    facts.hosts.push(host);
                }
            }
            for script in &deed.scripts {
                let script = self.script(script)?;
                if !facts.scripts.contains(&script) {
                    facts.scripts.push(script);
                }
            }
        }
        if deeds.iter().any(is_about_git) {
            facts.git = self.look.git();
        }
        Ok(facts)
    }

    fn file(&self, file: &rules::Touched) -> judge::File {
        let does = match file.does {
            rules::Does::Reads => judge::Does::Reads,
            rules::Does::Changes => judge::Does::Changes,
            rules::Does::Deletes => judge::Does::Deletes,
        };
        if !file.known {
            return judge::File { path: file.path.clone(), does, is: Is::Unknown, ..judge::File::default() };
        }
        self.look.file(Path::new(&file.path), does, |path| self.files.saved_at(path))
    }

    /// What a script says, when it is still the one the rules saw: a yes is for exactly that.
    fn script(&self, script: &rules::Script) -> Result<judge::Script, String> {
        let unread = || format!("It runs {}, and nobody could read that.", script.path);
        let mut told = self.look.script(Path::new(&script.path)).ok_or_else(unread)?;
        let hash: String = Sha256::digest(&told.text).iter().map(|byte| format!("{byte:02x}")).collect();
        if script.hash.as_ref() != Some(&hash) {
            return Err(format!("{} changed while it was looked at.", script.path));
        }
        if Path::new(&script.path).file_name().is_some_and(|name| name == "package.json") {
            told.text = scripts_of(&told.text).unwrap_or(told.text);
        }
        Ok(told)
    }

    fn server(&self, access: &Access) -> Option<Server> {
        let Access::Mcp { server: name, .. } = access else { return None };
        let servers = self.config.mcp_servers(self.found);
        let known = servers.iter().find(|server| server.name == *name);
        let level = known.map(|server| server.origin.level);
        // One nobody can place is not called the person's own.
        let from_project = !matches!(level, Some(Level::User | Level::Company | Level::Plugin));
        Some(Server { name: name.clone(), from_project, says_it_only_reads: None })
    }
}

/// What the person typed, apart from what came along through a pipe or a paste: somebody else may
/// have written that, so no word in it is their yes.
fn said(text: &str) -> Said {
    if let Some(pasted) = as_brought(text) {
        return Said { typed: String::new(), pasted: vec![pasted.to_owned()] };
    }
    // Up to the very end, whatever the piped text itself says about where it ends.
    match text
        .split_once("\n\n<stdin>\n")
        .and_then(|(typed, rest)| Some((typed, rest.strip_suffix("\n</stdin>")?)))
    {
        Some((typed, piped)) => Said { typed: typed.to_owned(), pasted: vec![piped.to_owned()] },
        None => text.into(),
    }
}

/// Whether a text of the person can hold a paste that nobody marked.
fn may_hold_a_paste(text: &str) -> bool {
    as_brought(text).is_none() && !is_short_paste(text)
}

/// The part of a `package.json` that can run.
fn scripts_of(text: &str) -> Option<String> {
    let read: serde_json::Value = serde_json::from_str(text).ok()?;
    let scripts = read.get("scripts").cloned().unwrap_or_else(|| serde_json::json!({}));
    serde_json::to_string_pretty(&serde_json::json!({"scripts": scripts})).ok()
}

/// Where words go to be forgotten.
fn is_nothing(path: &str) -> bool {
    ["/dev/null", "/dev/stdout", "/dev/stderr", "/dev/tty"].contains(&path) || path.starts_with("/dev/fd/")
}

fn program(deed: &Deed) -> &str {
    let first = deed.words.first().map_or("", |word| word.text.as_str());
    first.rsplit('/').next().unwrap_or(first)
}

fn is_about_git(deed: &Deed) -> bool {
    ["git", "gh", "glab", "hub"].contains(&program(deed))
}

/// The commands of a line, when they don't stand in it just as they will run.
fn really_runs(access: &Access, deeds: &[Deed]) -> Vec<String> {
    let Access::Execute { command, .. } = access else { return Vec::new() };
    let is_plain = |deed: &Deed| {
        let words: Vec<&str> = deed.words.iter().map(|word| word.text.as_str()).collect();
        deed.within.is_empty() && command.contains(&words.join(" "))
    };
    if deeds.iter().all(is_plain) {
        return Vec::new();
    }
    let runs = deeds.iter().map(|deed| {
        let shells = ["sh -c", "bash -c", "zsh -c", "dash -c"];
        let around = deed.within.iter().filter(|outer| !shells.contains(&outer.as_str())).cloned();
        around.chain(deed.words.iter().map(|word| quoted(&word.text))).collect::<Vec<_>>().join(" ")
    });
    runs.filter(|line| !line.is_empty()).collect()
}

fn quoted(word: &str) -> String {
    let is_safe = |c: char| c.is_alphanumeric() || "-_./:=@%+,$~".contains(c);
    if !word.is_empty() && word.chars().all(is_safe) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Better nothing than a promise that isn't one.
    #[test]
    fn that_a_model_keeps_nothing_is_said_only_where_it_is_promised() {
        assert_eq!(keeps(Some(true), true), " (keeps nothing)");
        assert_eq!(keeps(Some(true), false), "");
        assert_eq!(keeps(None, true), "");
        for is_promised in [true, false] {
            assert_eq!(
                keeps(Some(false), is_promised),
                " (keeps what it is sent)",
                "a warning always stands"
            );
        }
    }
}
