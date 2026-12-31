//! `blinkcode agents`: the sessions that are open right now, in every window and in every script,
//! and what they wait for.

use std::{
    io::{IsTerminal, Write},
    path::Path,
    time::{Duration, Instant},
};

use blinkcode_protocol::{Command, Decision, Part, PermissionMode, PlanAnswer};
use blinkcode_store::{ExportOptions, LiveSession, SessionId, SessionState, Store, WaitsFor};
use blinkcode_tui::{call_in_words, prose};
use serde_json::{Value, json};

use crate::{
    exit::Exit,
    interactive::branch,
    out,
    sessions::{Failure, failed, find, finish, in_json, open},
};

/// An answer is taken within a second. Longer than this means that nobody is there.
const HEARD_WITHIN: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Arguments {
    /// For scripts: one JSON object
    #[arg(long, global = true)]
    json: bool,
    /// Those that ended, too
    #[arg(long, short)]
    all: bool,
    #[command(subcommand)]
    what: Option<What>,
}

#[derive(Debug, clap::Subcommand)]
enum What {
    /// Print what was said in a session
    Show { session: String },
    /// Answer what a session waits for: yes, no, or your words. Shows the whole question first
    Answer {
        session: String,
        answer: Vec<String>,
        /// The question that is meant: its `request_id` from `--json`. A script has to name it,
        /// because the session can ask something else by now
        #[arg(long, value_name = "ID")]
        request: Option<String>,
    },
    /// Say something to a session. It hears it before its next step
    Say { session: String, words: Vec<String> },
    /// Stop what a session is doing. It can go on later
    Stop { session: String },
}

pub fn run(arguments: Arguments) -> Exit {
    finish(open().and_then(|(store, here)| act(arguments, &store, &here)))
}

fn act(arguments: Arguments, store: &Store, here: &Path) -> Result<Exit, Failure> {
    let Some(what) = arguments.what else {
        let live = store.live(None).look(if arguments.all { 50 } else { 0 }).map_err(failed)?;
        let live: Vec<&LiveSession> = live.iter().filter(|one| arguments.all || one.is_open).collect();
        if arguments.json {
            let list: Vec<Value> = live.iter().map(|one| about(store, one)).collect();
            out::line(&json!({ "agents": list }).to_string());
        } else {
            live.iter().for_each(|one| row(one));
            if live.is_empty() {
                out::note("No session is open.");
            }
        }
        return Ok(Exit::Done);
    };
    match what {
        What::Show { session } => {
            let id = find(store, &session, here)?;
            store.export(&id, &ExportOptions::default(), &mut std::io::stdout().lock()).map_err(failed)?;
        }
        What::Answer { session, answer, request } => {
            let id = find(store, &session, here)?;
            let one = look_at(store, &id)?;
            let meant =
                |one: &&WaitsFor| request.as_deref().is_none_or(|request| one.request_id() == request);
            let Some(waits_for) = one.waits_for.iter().find(meant) else {
                let words =
                    if request.is_some() { "It doesn't ask that any more." } else { "It waits for nothing." };
                return Err((Exit::Failed, words.into()));
            };
            let mut answer = answer.join(" ");
            if request.is_none() || answer.trim().is_empty() {
                let Some(said) = ask_person(waits_for, &answer)? else {
                    out::note("Nothing was answered.");
                    return Ok(Exit::Failed);
                };
                answer = said;
            }
            let command = read_answer(waits_for, &answer)?;
            store.tell(&id, &command).map_err(failed)?;
            let request = waits_for.request_id().to_owned();
            wait(store, &id, |now| now.waits_for.iter().all(|one| one.request_id() != request))?;
        }
        What::Say { session, words } => {
            let id = find(store, &session, here)?;
            let words = words.join(" ");
            if words.trim().is_empty() {
                return Err((
                    Exit::Usage,
                    "Say something, such as: blinkcode agents say its-id use tabs".into(),
                ));
            }
            store.tell(&id, &Command::Prompt { parts: vec![Part::Text { text: words }] }).map_err(failed)?;
        }
        What::Stop { session } => {
            let id = find(store, &session, here)?;
            let is_busy =
                |one: &LiveSession| matches!(one.state, SessionState::Works | SessionState::NeedsYou);
            if !is_busy(&look_at(store, &id)?) {
                out::note("It isn't doing anything.");
                return Ok(Exit::Done);
            }
            store.tell(&id, &Command::Interrupt).map_err(failed)?;
            wait(store, &id, |now| !is_busy(now))?;
            out::note(&format!("Stopped. To go on: blinkcode --resume {id}"));
        }
    }
    Ok(Exit::Done)
}

fn look_at(store: &Store, id: &SessionId) -> Result<LiveSession, Failure> {
    let live = store.live(None).look(0).map_err(failed)?;
    live.into_iter()
        .find(|one| one.summary.id == *id && one.is_open)
        .ok_or_else(|| (Exit::Failed, format!("Session {id} isn't open in any window.")))
}

/// Until the other program did what it was told. When it has ended, it did.
fn wait(store: &Store, id: &SessionId, is_so: impl Fn(&LiveSession) -> bool) -> Result<(), Failure> {
    let began = Instant::now();
    let mut list = store.live(None);
    while began.elapsed() < HEARD_WITHIN {
        let live = list.look(0).map_err(failed)?;
        match live.iter().find(|one| one.summary.id == *id && one.is_open) {
            Some(one) if !is_so(one) => std::thread::sleep(LOOK_AGAIN),
            _ => return Ok(()),
        }
    }
    Err((Exit::Failed, "It was told, and did not react. Look at its window.".into()))
}

/// Shows the whole question. What is typed is the answer, or a yes to the one that was given.
fn ask_person(waits_for: &WaitsFor, given: &str) -> Result<Option<String>, Failure> {
    let question = whole(waits_for).join("\n");
    if !std::io::stdin().is_terminal() {
        let id = waits_for.request_id();
        return Err((
            Exit::Usage,
            format!("{question}\n\nTo answer this one, add --request {id} and your answer."),
        ));
    }
    out::note(&question);
    if !given.trim().is_empty() {
        return Ok(out::ask(&format!("Answer “{given}”? [y/N] ")).map_err(failed)?.then(|| given.to_owned()));
    }
    let mut said = String::new();
    write!(std::io::stderr(), "› ").and_then(|()| std::io::stderr().flush()).map_err(failed)?;
    std::io::stdin().read_line(&mut said).map_err(failed)?;
    Ok(Some(said.trim().to_owned()).filter(|said| !said.is_empty()))
}

/// Everything a person has to see before a yes.
fn whole(waits_for: &WaitsFor) -> Vec<String> {
    match waits_for {
        WaitsFor::Permission { call, access, reason, destructive, .. } => {
            let mut lines = call_in_words(call.clone(), access.clone(), reason.clone(), *destructive);
            lines.push("Answer yes or no, or say what should be different.".into());
            lines
        }
        WaitsFor::Plan { plan, .. } => {
            vec![prose(plan).to_string(), "Answer yes, or say what should be different.".into()]
        }
        WaitsFor::Questions { questions, .. } => {
            let mut lines = Vec::new();
            for question in questions {
                lines.push(prose(&question.question).to_string());
                let options = question.options.iter().enumerate();
                lines.extend(options.map(|(at, option)| {
                    format!("{}  {}  {}", at + 1, prose(&option.label), prose(&option.description))
                }));
            }
            lines
        }
    }
}

fn read_answer(waits_for: &WaitsFor, answer: &str) -> Result<Command, Failure> {
    let request_id = waits_for.request_id().to_owned();
    match waits_for {
        WaitsFor::Permission { .. } => {
            let decision = match answer.trim().to_lowercase().as_str() {
                "yes" => Decision::Allow,
                "no" => Decision::Deny { feedback: None },
                // A no with a reason. Only a plain yes is one.
                words => Decision::Deny { feedback: Some(words.to_owned()) },
            };
            Ok(Command::Permission { request_id, decision })
        }
        WaitsFor::Plan { .. } => {
            let answer = match answer.trim() {
                yes if yes.eq_ignore_ascii_case("yes") => {
                    PlanAnswer::Approve { mode: PermissionMode::Default, plan: None }
                }
                no if no.eq_ignore_ascii_case("no") => PlanAnswer::Revise { feedback: None },
                words => PlanAnswer::Revise { feedback: Some(words.to_owned()) },
            };
            Ok(Command::AnswerPlan { request_id, answer })
        }
        WaitsFor::Questions { questions, .. } => {
            let [question] = questions.as_slice() else {
                return Err((
                    Exit::Failed,
                    "It asks several questions at once. Answer them in its window.".into(),
                ));
            };
            let option = answer.trim().parse::<usize>().ok().and_then(|number| number.checked_sub(1));
            let option = option.and_then(|at| question.options.get(at)).map(|option| option.label.clone());
            Ok(Command::Answer { request_id, answers: vec![option.unwrap_or_else(|| answer.to_owned())] })
        }
    }
}

fn state_name(state: SessionState) -> &'static str {
    match state {
        SessionState::NeedsYou => "needs you",
        SessionState::Works => "works",
        SessionState::Done => "done",
        SessionState::Stopped => "stopped",
    }
}

fn row(one: &LiveSession) {
    let folder = one.folder.file_name().unwrap_or_default().to_string_lossy();
    out::line(&format!(
        "{}  {:<9}  {}  ({folder})",
        one.summary.id,
        state_name(one.state),
        one.summary.title
    ));
    for waits_for in &one.waits_for {
        let asks = match waits_for {
            WaitsFor::Permission { title, .. } => title.as_str(),
            WaitsFor::Questions { questions, .. } => questions.first().map_or("", |one| &one.question),
            WaitsFor::Plan { .. } => "whether to do this plan",
        };
        out::line(&format!("    asks: {asks}"));
    }
    if one.waits_for.is_empty() && !one.line.is_empty() {
        out::line(&format!("    {}", one.line));
    }
}

fn about(store: &Store, one: &LiveSession) -> Value {
    let mut about = in_json(store, &one.summary);
    about["state"] = json!(one.state);
    about["line"] = json!(one.line);
    about["waits_for"] = json!(one.waits_for);
    about["open"] = json!(one.is_open);
    about["branch"] = json!(branch(&one.folder));
    about
}
