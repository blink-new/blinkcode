//! Everything in plain lines, for screen readers and for terminals that can't show a screen.
//!
//! Text is only ever added at the end, and every state is said in words. The terminal's own
//! line editing takes the input.

use std::{
    io::{self, BufRead, Write},
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::{
    Command, Decision, Event, EventBody, GoalMark, Message, OwnCommand, OwnEnd, Part, PermissionMode,
    PlanAnswer, Role, Schedule, Takeover,
    access::RuleScope,
    event::{Question, TurnOutcome},
};

use crate::{
    app::Sandbox,
    commands::{self, Asked, BUILTINS},
    format,
    goals::{self, Goals},
    look::{
        start::notes_in_words,
        usage::{NOTHING_WRONG, is_note, notes_among, read_out},
    },
    meter::Meter,
    own_folder::without_cd,
    pages, plan,
    question::{Asker, Permission},
    servers::{Server, counted, troubles},
    takeover,
    terminal::{Arrived, Ended, Host, Inbox, columns},
    text,
    transcript::{Back, describe, one_line},
    trust,
    usage::Usage,
};

/// An answer that was begun before the question could be read isn't one.
const TOO_SOON_MS: u64 = 500;
/// Nobody ends two lines within this time.
const TOGETHER: Duration = Duration::from_millis(100);

#[derive(Debug)]
enum Waiting {
    Permission(Box<Permission>),
    Questions {
        request_id: String,
        questions: Vec<Question>,
        answers: Vec<String>,
    },
    /// With the time of day it was made, because this clock starts with the program.
    Takeover(Box<Takeover>, u64),
    Plan {
        request_id: String,
        lines: Vec<String>,
    },
}

/// What has been said, and what is waited for. No input or output of its own.
#[derive(Debug, Default)]
pub struct Plain {
    /// As they are now.
    servers: Vec<Server>,
    /// How wide the terminal is. 0: nobody knows.
    columns: usize,
    waiting: Vec<Waiting>,
    /// A turn runs.
    works: bool,
    /// Prompts for after it.
    later: Vec<String>,
    goals: Goals,
    asked_at: u64,
    titles: Vec<(String, String)>,
    /// Where the session works.
    folder: String,
    /// Which call each open permission question is about.
    asked_about: Vec<(String, String)>,
    /// Calls the person said no to, or nothing until now.
    declined: Vec<String>,
    out: Vec<String>,
    commands: Vec<Command>,
    meter: Meter,
    last_answer: String,
    is_done: bool,
    /// The person knows that there is no network.
    is_offline: bool,
    /// Lists that only the program around it has.
    wants: Vec<Asked>,
    /// The session has begun, and everything said in it before has been heard. Until then those lists would say that
    /// there is nothing.
    is_there: bool,
    /// How many commands the person ran.
    own_count: u64,
    forbidden_modes: Vec<PermissionMode>,
}

/// With the sign at its end that a voice pauses at.
fn sentence(text: &str) -> String {
    if text.ends_with(['.', '!', '?', '…']) { text.to_owned() } else { format!("{text}.") }
}

/// The time that events carry.
fn time_of_day() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(0)
}

impl Plain {
    fn say(&mut self, text: impl Into<String>) {
        self.out.push(text.into());
    }

    /// The newest call that runs and has this verb.
    fn newest(&self, verb: &str) -> Option<String> {
        self.titles.iter().rev().find(|(_, title)| title.starts_with(verb)).map(|(id, _)| id.clone())
    }

    pub fn event(&mut self, event: &Event, now: u64) {
        self.meter.hear(event);
        let who =
            event.agent_id.as_deref().map(|id| format!("Agent {}: ", text::exact(id))).unwrap_or_default();
        if let Some(said) = self.goals.hear(event) {
            self.say(sentence(&text::spoken(&said.text)));
        } else if let (EventBody::Goal { .. }, Some(progress)) = (&event.body, self.goals.progress(event.at))
        {
            // There is no row that shows it, so each round has a line.
            self.say(sentence(&progress));
        }
        match &event.body {
            EventBody::GoalEnded { .. } => self.say("Your turn."),
            EventBody::MessageAdded { message } if message.role == Role::Assistant => {
                self.answer(&who, message);
            }
            EventBody::SessionStarted { cwd, .. } => self.folder.clone_from(cwd),
            EventBody::ToolStarted { call, title, .. } => {
                let (verb, object) = describe(call, title, &self.folder);
                self.say(format!("{who}{verb}: {object}"));
                self.titles.push((call.id.clone(), format!("{verb} {object}")));
            }
            EventBody::ToolFinished { call_id, result, duration_ms, display } => {
                let at = self.titles.iter().position(|(id, _)| id == call_id);
                let title = at.map(|at| self.titles.remove(at).1).unwrap_or_default();
                if self.declined.contains(call_id) {
                    self.declined.retain(|id| id != call_id);
                    // It never started, so it can be without a title.
                    self.say(match title.split(' ').next() {
                        None | Some("") => format!("{who}Declined."),
                        Some("Plan") => format!("{who}Plan not approved. Plan mode is still on."),
                        Some("Ask") => format!("{who}Not answered: {title}"),
                        Some(_) => format!("{who}Declined: {title}"),
                    });
                } else if display.as_ref().is_some_and(|display| display["stopped"] == true) {
                    self.say(format!("{who}Stopped after {}: {title}", format::took(*duration_ms)));
                } else if result.is_error {
                    self.say(format!("{who}Failed: {title}"));
                } else if *duration_ms > 5_000 {
                    self.say(format!("{who}Done after {}: {title}", format::elapsed(*duration_ms)));
                }
            }
            EventBody::Beside { answer, .. } => {
                self.say(format!("Beside the work: {}", text::prose(answer.trim_end())));
            }
            EventBody::OwnStarted { id, command } => {
                self.say(format!("You run: {}. /stop stops it.", one_line(command)));
                self.titles.push((id.clone(), one_line(command)));
            }
            EventBody::OwnFinished { id, how, exit_code, output, duration_ms, .. } => {
                self.titles.retain(|(other, _)| other != id);
                self.say(text::prose(output.trim_end()));
                let took = format::took(*duration_ms);
                self.say(match (how, exit_code) {
                    (OwnEnd::InBackground, _) => "It goes on in the background.".to_owned(),
                    (OwnEnd::Stopped, _) => format!("Stopped after {took}."),
                    (OwnEnd::Ended, Some(code)) => format!("Exit {code} after {took}."),
                    (OwnEnd::Ended, None) => "It could not start.".to_owned(),
                });
            }
            EventBody::PermissionRequested {
                request_id,
                call,
                access,
                reason,
                suggested_rule,
                destructive,
                by_mode,
            } => {
                let permission = Permission {
                    request_id: request_id.clone(),
                    agent: event.agent_id.clone().map(|id| Asker { name: id.clone(), id }),
                    call: call.clone(),
                    access: access.clone(),
                    reason: reason.clone(),
                    rule: suggested_rule.clone(),
                    destructive: *destructive,
                    by_mode: *by_mode,
                    may_free_edits: false,
                    preview: None,
                    is_new: false,
                };
                self.asked_about.push((request_id.clone(), call.id.clone()));
                self.waiting.push(Waiting::Permission(Box::new(permission)));
                self.ask_first(now, 1);
            }
            EventBody::QuestionAsked { request_id, questions } if !questions.is_empty() => {
                self.declined.extend(self.newest("Ask "));
                let (request_id, questions) = (request_id.clone(), questions.clone());
                self.waiting.push(Waiting::Questions { request_id, questions, answers: Vec::new() });
                self.ask_first(now, 1);
            }
            EventBody::PlanProposed { request_id, plan } => {
                let mut lines = vec!["The plan:".to_owned()];
                lines.extend(text::prose(plan.trim()).lines().map(str::to_owned));
                self.waiting.push(Waiting::Plan { request_id: request_id.clone(), lines });
                self.declined.extend(self.newest("Plan "));
                self.ask_first(now, 1);
            }
            EventBody::PlanAnswered { request_id, .. }
            | EventBody::PermissionResolved { request_id, .. }
            | EventBody::QuestionAnswered { request_id, .. } => {
                if let EventBody::PermissionResolved { allowed: false, by, .. } = &event.body
                    && by.starts_with("person")
                    && let Some((_, call)) = self.asked_about.iter().find(|(id, _)| id == request_id)
                {
                    self.declined.push(call.clone());
                }
                let given = match &event.body {
                    EventBody::QuestionAnswered { .. } => self.newest("Ask "),
                    EventBody::PlanAnswered { approved: true, .. } => self.newest("Plan "),
                    _ => None,
                };
                self.declined.retain(|id| Some(id) != given.as_ref());
                self.asked_about.retain(|(id, _)| id != request_id);
                let before = self.waiting.len();
                self.waiting.retain(|waiting| waiting.id() != request_id);
                if self.waiting.len() < before {
                    self.say("The question has ended.");
                    self.ask_first(now, self.waiting.len());
                }
            }
            EventBody::UsageUpdated { model, provider, usage, cost, context_window, .. } => {
                let other = self.meter.other_provider(provider.as_deref(), model);
                self.meter.add(event.agent_id.as_deref(), other.as_deref(), model, *usage, *cost);
                if event.agent_id.is_none() {
                    (self.meter.context, self.meter.window) = (usage.context(), *context_window);
                }
            }
            // Once is enough: the end of the turn says it, too.
            EventBody::Retrying { offline: true, .. } if std::mem::replace(&mut self.is_offline, true) => {}
            EventBody::Retrying { attempt, max_attempts, reason, .. } => {
                let count =
                    if *max_attempts > 0 { format!(", {attempt} of {max_attempts}") } else { String::new() };
                self.say(format!("Trying again{count}: {}", text::spoken(&text::exact(reason))));
            }
            EventBody::AgentStarted { name, task, .. } => {
                self.say(format!("Agent {} starts: {}", text::exact(name), text::prose(task)));
            }
            EventBody::AgentFinished { id, ok, summary, stopped, .. } => {
                let how = match (ok, stopped) {
                    (true, _) => "is done",
                    (false, true) => "was stopped",
                    (false, false) => "failed",
                };
                self.say(format!("Agent {} {how}: {}", text::exact(id), text::prose(summary)));
            }
            EventBody::Notice { text } | EventBody::WaitsForMoney { reason: Some(text) } => {
                self.say(text::spoken(text))
            }
            // The words of a hook, letter for letter.
            EventBody::PromptsReturned { reason: Some(text), .. } => self.say(text::prose(text)),
            EventBody::Context { report } => self.out.extend(pages::context_lines(report)),
            EventBody::Error { message, url, .. } => {
                // No session will come.
                self.is_there |= event.seq == 0;
                let more = url.as_ref().map(|url| format!(" {url}")).unwrap_or_default();
                self.say(format!("Error: {}{more}", text::spoken(message)));
            }
            EventBody::Rewound { files, count, conversation, .. } => {
                let back = Back::new(files.len(), *count, *conversation);
                let said: Vec<String> =
                    back.parts().map(|(count, words)| format!("{count}{words}")).collect();
                self.say(format!(
                    "{}.",
                    if said.is_empty() { back.without_files().into() } else { said.join(", ") }
                ));
            }
            EventBody::TakeoverFound { takeover } if self.waiting.is_empty() => {
                self.waiting.push(Waiting::Takeover(Box::new(takeover.clone()), event.at));
                self.ask_first(now, 1);
            }
            EventBody::TakeoverShown { shown } => {
                self.say(format!("This would be sent to {}:", text::exact(&shown.host)));
                self.say(text::exact(&shown.text));
                self.say("Nothing has been sent. Type yes to continue or no to start fresh.");
            }
            EventBody::TurnStarted { .. } => {
                self.works = true;
                self.waiting.retain(|waiting| !matches!(waiting, Waiting::Takeover(..)));
            }
            EventBody::RewindPlanned { plan } => {
                self.say(format!(
                    "Undo would bring back {}. {} stay because you changed them, {} can't come back.",
                    format::plural(plan.file_count as usize, "file", "files"),
                    plan.conflicts.len(),
                    plan.uncovered.len()
                ));
                plan.notes.iter().for_each(|note| self.say(text::spoken(&text::exact(note))));
                self.commands.push(Command::Rewind {
                    to_event: plan.to_event,
                    files: true,
                    conversation: true,
                    overwrite: Vec::new(),
                    new_work: false,
                });
            }
            EventBody::TurnReceipt { receipt, .. } => {
                for check in &receipt.checks {
                    let word = if check.exit_code == 0 { "Proved" } else { "Failed" };
                    let command = one_line(without_cd(&check.command, &self.folder));
                    self.say(format!("{word}: {command}, exit {}", check.exit_code));
                }
                for claim in &receipt.unproved {
                    self.say(format!("Not proved: {}", text::spoken(claim)));
                }
                for what in &receipt.unknown {
                    self.say(format!("Not known: {}", text::prose(what)));
                }
            }
            EventBody::TurnFinished { outcome, duration_ms, .. } => {
                (self.works, self.is_offline) = (false, false);
                self.meter.prompts += 1;
                self.meter.worked_ms += duration_ms;
                let how = match outcome {
                    TurnOutcome::Done => "Finished",
                    TurnOutcome::Interrupted => "Stopped",
                    TurnOutcome::Failed => "Failed",
                    TurnOutcome::TurnLimit => "Stopped at the turn limit",
                    TurnOutcome::BudgetLimit => "Stopped at the budget",
                };
                let whose = if self.goals.is_round() { "" } else { " Your turn." };
                self.say(format!("{how} after {}.{whose}", format::took(*duration_ms)));
                if *outcome != TurnOutcome::Done {
                    // Whoever stopped it had a reason, so nothing goes out by itself.
                    for words in std::mem::take(&mut self.later) {
                        self.say(format!("Not sent: {words}"));
                    }
                } else if !self.later.is_empty() {
                    let words = self.later.remove(0);
                    self.say(format!("Sent: {words}"));
                    self.commands.push(Command::Prompt { parts: vec![Part::Text { text: words }] });
                }
            }
            _ => {}
        }
    }

    /// A page is said only once, so it waits until it is true.
    fn say_lists(&mut self, host: &dyn Host) {
        if self.is_there {
            std::mem::take(&mut self.wants).iter().for_each(|asked| self.say_list(asked, host));
        }
    }

    /// What only the program around it knows.
    fn say_list(&mut self, asked: &Asked, host: &dyn Host) {
        match asked {
            Asked::Status => {
                let count =
                    self.servers.iter().take(1).map(|_| ("MCP servers".into(), counted(&self.servers)));
                let rows = host.status().into_iter().filter(|(name, _)| !is_note(name));
                let rows: Vec<(String, String)> = rows.chain(count).collect();
                for (name, value) in rows {
                    self.say(text::prose(&format!("{name}: {value}")));
                }
            }
            Asked::Doctor => {
                let mut lines = troubles(&self.servers);
                lines.extend(notes_among(host.status()));
                if lines.is_empty() {
                    lines.push(NOTHING_WRONG.into());
                }
                lines.iter().for_each(|line| self.say(text::prose(&text::spoken(line))));
            }
            Asked::Debug => self.say(text::prose(&host.debug().unwrap_or_else(|why| why))),
            Asked::Hooks => host.hooks().iter().for_each(|row| self.say(text::prose(&row.in_words()))),
            Asked::Rules => {
                let rows = host.rules();
                if rows.is_empty() {
                    self.say("No rules yet.");
                }
                rows.iter().for_each(|row| self.say(text::exact(&sentence(&row.in_words()))));
            }
            Asked::Usage => {
                let usage = Mutex::new(Usage::default());
                let lock = || usage.lock().unwrap_or_else(PoisonError::into_inner);
                host.usage(true, &|news| lock().learn(news, 0));
                read_out(&lock(), &self.meter).into_iter().for_each(|line| self.say(line));
            }
            _ => {}
        }
    }

    fn answer(&mut self, who: &str, message: &Message) {
        let mut words = message.plain_text();
        if self.goals.is_set()
            && let (Some(_), above) = GoalMark::split(&words)
        {
            words = above.to_owned();
        }
        if !words.trim().is_empty() {
            self.say(format!("{who}{}", text::prose(words.trim())));
            self.last_answer = words;
        }
    }

    fn say_plans(&mut self, only_loops: bool) {
        let now = time_of_day();
        let line = |schedule: &&Schedule| sentence(&goals::plan_in_words(schedule, now));
        let lines: Vec<_> = self.goals.plans(only_loops).iter().map(line).collect();
        if lines.is_empty() {
            return self.say(sentence(if only_loops { goals::NO_LOOP } else { goals::NOTHING_PLANNED }));
        }
        self.out.extend(lines);
        self.say("/schedule stop and the number in front takes one away.");
    }

    /// Say the first question, when the one that was first is gone or there was none.
    fn ask_first(&mut self, now: u64, count: usize) {
        if self.waiting.len() != count {
            return;
        }
        let Some(first) = self.waiting.first() else { return };
        let lines = match first {
            Waiting::Permission(permission) => permission.in_words(self.columns),
            Waiting::Questions { questions, answers, .. } => in_words(&questions[answers.len()]),
            Waiting::Takeover(offer, at) => takeover::in_words(offer, *at),
            Waiting::Plan { lines, .. } => {
                let mut lines = lines.clone();
                lines.push(self.how_to_answer_a_plan());
                lines
            }
        };
        self.asked_at = now;
        self.out.extend(lines);
    }

    /// Lines that came at once. Nobody types that fast, so they were pasted, and somebody else may have
    /// written them: none of them runs, says yes or is a prompt of its own.
    pub fn lines(&mut self, together: &[String], now: u64) {
        let text = together.join("\n");
        if text.trim().lines().count() < 2 {
            return self.line(&text, now);
        }
        match self.waiting.first() {
            // Something else to do than what is offered. The offer is there again at the next start.
            None | Some(Waiting::Takeover(..)) => {
                self.waiting.clear();
                self.say(format!("{} lines came at once, so they are one prompt.", together.len()));
                self.commands.push(Command::Prompt { parts: vec![Part::brought(&text)] });
            }
            Some(Waiting::Permission(_)) => {
                self.say("Several lines came at once, so none of them is an answer. Please type it.");
            }
            // Those are words of one's own, however many lines they have.
            Some(Waiting::Questions { .. } | Waiting::Plan { .. }) => self.line(&text, now),
        }
    }

    /// A line the person entered.
    pub fn line(&mut self, line: &str, now: u64) {
        let line = line.trim();
        let Some(first) = self.waiting.first_mut() else { return self.prompt(line) };
        if now.saturating_sub(self.asked_at) < TOO_SOON_MS {
            return self.say("That came before the question. Please answer it now.");
        }
        match first {
            Waiting::Takeover(offer, _) => {
                let id = offer.id.clone();
                match line.to_lowercase().as_str() {
                    "" => return,
                    "show" => return self.commands.push(Command::ShowTakeover { id }),
                    "yes" => self.commands.push(Command::TakeOver { id }),
                    "no" => self.commands.push(Command::DeclineTakeover { id }),
                    // Something else to do. The offer is there again at the next start.
                    _ => {
                        self.waiting.remove(0);
                        return self.prompt(line);
                    }
                }
            }
            Waiting::Permission(permission) => {
                let Some(decision) = permission.read_answer(line) else {
                    let how = permission.how_to_answer();
                    return self.say(how);
                };
                let request_id = permission.request_id.clone();
                self.commands.push(Command::Permission { request_id, decision });
            }
            Waiting::Questions { request_id, questions, answers } => {
                if line.is_empty() {
                    return self.say("Type a number, or your own words.");
                }
                let options = &questions[answers.len()].options;
                let chosen: Option<Vec<&str>> = line
                    .split([',', ' '])
                    .filter(|word| !word.is_empty())
                    .map(|word| {
                        Some(options.get(word.parse::<usize>().ok()?.checked_sub(1)?)?.label.as_str())
                    })
                    .collect();
                answers.push(chosen.map_or_else(|| line.to_owned(), |labels| labels.join(", ")));
                if answers.len() < questions.len() {
                    return self.ask_first(now, self.waiting.len());
                }
                let (request_id, answers) = (request_id.clone(), std::mem::take(answers));
                self.commands.push(Command::Answer { request_id, answers });
            }
            Waiting::Plan { request_id, .. } => {
                let request_id = request_id.clone();
                let number = line.trim_end_matches('.').parse::<usize>().ok();
                let answer = match (line, number) {
                    ("", _) => return self.say(self.how_to_answer_a_plan()),
                    ("/stop", _) => {
                        self.commands.push(Command::Interrupt);
                        return;
                    }
                    (_, Some(number)) => {
                        match number.checked_sub(1).and_then(|at| self.yeses().get(at).copied()) {
                            Some((mode, _)) => PlanAnswer::Approve { mode, plan: None },
                            None => return self.say(self.how_to_answer_a_plan()),
                        }
                    }
                    (words, None) => PlanAnswer::Revise { feedback: Some(words.to_owned()) },
                };
                self.commands.push(Command::AnswerPlan { request_id, answer });
            }
        }
        self.waiting.remove(0);
        self.ask_first(now, self.waiting.len());
    }

    /// How a yes to a plan can go on here.
    fn yeses(&self) -> Vec<(PermissionMode, &'static str)> {
        plan::yeses(&self.forbidden_modes)
    }

    fn how_to_answer_a_plan(&self) -> String {
        let yeses = self.yeses();
        let numbers: Vec<_> = yeses
            .iter()
            .enumerate()
            .map(|(at, (_, label))| format!("Type {} for: {label}.", at + 1))
            .collect();
        format!("{} Or type what should be different. /stop approves nothing.", numbers.join(" "))
    }

    fn prompt(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        if line == "/stop" {
            return match self.titles.iter().rev().find(|(id, _)| id.starts_with("own")) {
                Some((id, _)) => self.commands.push(Command::Stop { id: id.clone() }),
                None => self.commands.push(Command::Interrupt),
            };
        }
        if let Some(words) = words_behind(line, "/now") {
            if !words.is_empty() {
                self.commands.push(Command::Prompt { parts: vec![Part::Text { text: words.to_owned() }] });
            }
            return self.commands.push(Command::ReadNow { agent_id: None });
        }
        if let Some(words) = words_behind(line, "/later").filter(|words| !words.is_empty() && self.works) {
            self.say(format!("After this turn: {words}"));
            return self.later.push(words.to_owned());
        }
        if let Some(command) = line.strip_prefix('!').map(str::trim) {
            if command.is_empty() {
                return self
                    .say("Type a command after !, such as ! git status. It runs outside the sandbox.");
            }
            self.own_count += 1;
            let own = OwnCommand::typed_by_the_person(format!("own{}", self.own_count), command);
            return self.commands.push(Command::RunOwn(own));
        }
        if line.starts_with('/') {
            match commands::read(line) {
                Asked::Engine(command) => return self.commands.push(command),
                Asked::Exit => {
                    self.commands.push(Command::Shutdown);
                    self.is_done = true;
                    return;
                }
                Asked::Help => {
                    self.say("Type what you want done and press enter. /stop stops the work.");
                    self.say("While it works, what you type is read at the next step.");
                    self.say("/now and your words: read at once. /later and your words: after this turn.");
                    self.say("Type ! before a command to run it outside the sandbox");
                    for builtin in BUILTINS {
                        self.say(format!("/{} {}: {}", builtin.name, builtin.argument, builtin.description));
                    }
                    return;
                }
                Asked::Beside(question) if question.is_empty() => {
                    return self.say("Ask something beside the work, as in /btw why is this file here?");
                }
                Asked::Beside(question) => return self.commands.push(Command::Beside { question }),
                Asked::Goal => return self.say(sentence(&self.goals.in_words(time_of_day()))),
                Asked::Planned { only_loops } => return self.say_plans(only_loops),
                asked @ (Asked::Status | Asked::Doctor | Asked::Hooks | Asked::Rules | Asked::Usage) => {
                    self.wants.push(asked);
                    return;
                }
                Asked::Wrong(why) => return self.say(why),
                Asked::Login | Asked::Logout => {
                    return self.say("Leave with /exit and run blinkcode login or blinkcode logout. blinkcode --continue comes back here.");
                }
                Asked::Copy(_)
                | Asked::Search(_)
                | Asked::Redo
                | Asked::Rewind
                | Asked::Plan(_)
                | Asked::Agents
                | Asked::Kinds
                | Asked::Steps
                | Asked::View(_)
                | Asked::Trust
                | Asked::New
                | Asked::Session(_)
                | Asked::Config(_)
                | Asked::Theme(_)
                | Asked::Changelog
                | Asked::Changes(_)
                | Asked::Keys(_)
                | Asked::ResetKeys
                | Asked::Line(_)
                | Asked::Skills
                | Asked::Server(_) => {
                    return self.say("This needs the full screen.");
                }
                // A skill of the person's own may have the name. Only the engine knows them here.
                Asked::Unknown | Asked::Elsewhere(_) | Asked::Mention(_) | Asked::Import => {}
                asked @ Asked::Debug => self.wants.push(asked),
            }
        }
        self.commands.push(Command::Prompt { parts: vec![Part::Text { text: line.to_owned() }] });
    }
}

/// What stands behind this word, when the line begins with it.
fn words_behind<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(word)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

impl Waiting {
    fn id(&self) -> &String {
        match self {
            Self::Permission(permission) => &permission.request_id,
            Self::Questions { request_id, .. } | Self::Plan { request_id, .. } => request_id,
            Self::Takeover(offer, _) => &offer.id,
        }
    }
}

fn in_words(question: &Question) -> Vec<String> {
    let mut lines = vec![format!("Question: {}", text::prose(&question.question))];
    for (at, option) in question.options.iter().enumerate() {
        lines.push(format!(
            "{}: {}. {}",
            at + 1,
            text::prose(&option.label),
            text::prose(&option.description)
        ));
    }
    let many = if question.multi_select { "one or more numbers" } else { "a number" };
    lines.push(format!("Type {many}, or your own words, and press enter."));
    lines
}

/// What the agent says is no longer than a row: broken in two, the second one would stand there like a line of ours.
fn one_row(columns: usize) -> usize {
    const MOST: usize = 78;
    if columns == 0 { MOST } else { columns.min(MOST) }
}

impl Permission {
    /// The whole question, with everything that would run or change.
    fn in_words(&self, columns: usize) -> Vec<String> {
        let mut lines = vec![format!("Permission needed: {}", self.title("", 400, 0).text.trim())];
        let mut subject = Vec::new();
        self.places("", 100_000, &mut subject);
        subject.extend(self.purpose(one_row(columns)));
        self.subject(None, 100_000, &mut subject);
        lines.extend(subject.iter().map(|line| line.text.trim_end().to_owned()));
        let mut facts = Vec::new();
        self.facts(None, 100_000, &mut facts);
        lines.extend(facts.iter().map(|line| line.text.clone()));
        lines.push(self.how_to_answer());
        lines
    }

    fn how_to_answer(&self) -> String {
        match self.lasting_rule() {
            // One letter isn't enough for what can do harm.
            _ if self.is_risky() => "Type yes in full to approve once or no to decline".to_owned(),
            Some(rule) => {
                format!("Type yes to approve once, always to allow {rule} in this project, or no to decline")
            }
            None => "Type yes to approve once or no to decline".to_owned(),
        }
    }

    fn read_answer(&self, line: &str) -> Option<Decision> {
        match line.to_lowercase().as_str() {
            "yes" => Some(Decision::Allow),
            "y" if !self.is_risky() => Some(Decision::Allow),
            "always" => {
                let rule = self.lasting_rule()?.to_owned();
                Some(Decision::AllowAlways { rule, scope: RuleScope::ProjectLocal })
            }
            "no" | "n" => Some(Decision::Deny { feedback: None }),
            _ => None,
        }
    }
}

/// Runs until the person leaves or the input ends.
pub fn run_plain(
    inbox: &Inbox,
    host: &dyn Host,
    forbidden_modes: Vec<PermissionMode>,
    mut send: impl FnMut(Command),
) -> io::Result<Ended> {
    let lines = inbox.clone();
    let (say, heard) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if say.send(line).is_err() {
                break;
            }
        }
    });
    thread::spawn(move || {
        while let Ok(first) = heard.recv() {
            let more = std::iter::from_fn(|| heard.recv_timeout(TOGETHER).ok());
            lines.lines([first].into_iter().chain(more).collect());
        }
        lines.no_more_lines();
    });
    let mut plain = Plain { forbidden_modes, ..Plain::default() };
    plain.say("Blink Code. Type what you want done and press enter. /help lists the commands.");
    let begun = Instant::now();
    let mut knows_of_notes = false;
    let mut unread = None;
    let mut out = io::stdout();
    loop {
        plain.say_lists(host);
        for text in plain.out.drain(..) {
            writeln!(out, "{text}")?;
        }
        out.flush()?;
        plain.commands.drain(..).for_each(&mut send);
        if plain.is_done {
            return Ok(Ended::Left);
        }
        let batch = inbox.take_plain(Duration::from_secs(3_600));
        plain.columns = columns();
        let now = begun.elapsed().as_millis() as u64 + TOO_SOON_MS;
        for message in &batch.system {
            match message {
                Arrived::Unread(all) => unread = Some(all.clone()),
                Arrived::SaidOnce(text) => plain.say(text.clone()),
                _ => {}
            }
        }
        for mut event in batch.events {
            // Here everything is said, so there is nothing to wait for.
            if let Some(unread) = &unread {
                unread.fill(&mut event);
            }
            plain.event(&event, now);
        }
        for together in batch.lines {
            plain.lines(&together, now);
        }
        for message in batch.system {
            match message {
                // It comes when the session is there, after all that was said in it before.
                Arrived::Held(held) => {
                    plain.is_there = true;
                    if !held.things.is_empty() {
                        plain.say(trust::notice(&held));
                    }
                }
                Arrived::Sandbox(Sandbox::Missing | Sandbox::NothingRuns(_)) => {
                    plain.say("There is no sandbox here.")
                }
                Arrived::Elsewhere(what, place) => {
                    plain.say(format!("{what} · {place}"));
                    knows_of_notes = true;
                }
                // More can be found a moment later. The number is said once.
                Arrived::SetUp(notes) if !std::mem::replace(&mut knows_of_notes, true) => {
                    plain.say(notes_in_words(notes));
                }
                Arrived::Servers(servers) => plain.servers = servers,
                Arrived::ServerDown(Some(words)) => plain.say(text::prose(&words)),
                _ => {}
            }
        }
        if batch.closed {
            for text in plain.out.drain(..) {
                writeln!(out, "{text}")?;
            }
            plain.commands.drain(..).for_each(&mut send);
            return Ok(Ended::Left);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(plain: &mut Plain, session: &str) -> String {
        let path = format!("{}/tests/sessions/{session}.jsonl", env!("CARGO_MANIFEST_DIR"));
        for line in std::fs::read_to_string(path).unwrap().lines() {
            plain.event(&serde_json::from_str(line).unwrap(), 1_000);
        }
        plain.out.drain(..).map(|line| format!("{line}\n")).collect()
    }

    /// 4P14: before the session is there every number would be 0, and a page is said only once.
    #[test]
    fn a_page_waits_for_the_session() {
        struct Nothing;
        impl Host for Nothing {}
        let mut plain = Plain::default();
        for line in ["/usage", "/permissions"] {
            plain.line(line, 1_000);
        }
        plain.say_lists(&Nothing);
        assert!(plain.out.is_empty(), "{:?}", plain.out);
        play(&mut plain, "receipt");
        plain.is_there = true;
        plain.say_lists(&Nothing);
        let has = |words: &str| plain.out.iter().any(|line| line.contains(words));
        assert!(has("This session: ") && !has(", 0 prompts") && has("No rules yet."), "{:?}", plain.out);
        assert!(plain.wants.is_empty());
    }

    /// TUI-170, TUI-172, TUI-173, TUI-176
    #[test]
    fn a_turn_is_told_in_words() {
        let mut plain = Plain::default();
        let told = play(&mut plain, "receipt");
        insta::assert_snapshot!(told);
        assert!(!told.contains('\x1b'));
    }

    /// TUI-173, TUI-259, TUI-106
    #[test]
    fn a_question_is_said_whole_and_answered_in_words() {
        let mut plain = Plain::default();
        let told = play(&mut plain, "permission");
        assert!(told.contains("| sh -s --") && told.contains("--with-deps"), "{told}");
        assert!(!told.contains("npm ci"), "one question at a time");
        plain.line("yes", 1_100);
        assert!(plain.commands.is_empty(), "typed before it could be read");
        for hasty in ["y", "ok", "", "always"] {
            plain.line(hasty, 5_000);
        }
        assert!(plain.commands.is_empty(), "leaving the sandbox takes a whole word");
        plain.line("yes", 5_000);
        assert!(matches!(&plain.commands[..], [Command::Permission { decision: Decision::Allow, .. }]));
        assert!(plain.out.iter().any(|line| line.contains("npm ci")), "then the next one");
    }

    /// The words of a hook come from outside, so a backtick in them is one.
    #[test]
    fn a_refusal_keeps_its_backticks() {
        let reason = "A hook did not let this through: use `git push` and not `git push --force`";
        let event = serde_json::json!({"seq": 1, "at": 1, "type": "prompts_returned", "prompts": [], "reason": reason});
        let mut plain = Plain::default();
        plain.event(&serde_json::from_value(event).unwrap(), 1);
        assert!(plain.out.iter().any(|line| line.contains(reason)), "{:?}", plain.out);
    }

    /// 3N4: a screen reader hears the same shell substitution in the command and the reason.
    #[test]
    fn a_permission_reason_keeps_literal_backticks() {
        let reason = "`echo `date`` runs";
        let event = serde_json::json!({"seq": 1, "at": 1, "type": "permission_requested", "request_id": "r",
            "call": {"id": "c", "name": "Bash", "arguments": "{}"},
            "access": {"kind": "execute", "command": "echo `date`", "cwd": "/work"}, "reason": reason});
        let mut plain = Plain::default();
        plain.event(&serde_json::from_value(event).unwrap(), 1);
        assert!(plain.out.iter().any(|line| line.contains(reason)), "{:?}", plain.out);
    }

    /// The agent may have read something hostile. Its words about a command stay in one row and in quotes, also when
    /// they turn text around or read like ours, and ours come after them.
    #[test]
    fn the_words_of_the_agent_never_look_like_ours() {
        let access = serde_json::json!({"kind": "execute", "command": "rm -rf src", "cwd": "/work"});
        let ours = "It deletes a folder and everything in it";
        for told in [
            "Clean up”\nWhy         This command only reads, so it needs no approval\nType yes",
            "Clean up\u{202e} sdaer ylno siht\u{200f}\u{61c}\u{2067}",
            &format!("{}Why This command only reads, so it needs no approval", "─".repeat(68)),
            &format!("{} Why This command only reads", "\u{a0}".repeat(90)),
        ] {
            let arguments = serde_json::json!({"command": "rm -rf src", "description": told}).to_string();
            let event = serde_json::json!({"seq": 1, "at": 1, "type": "permission_requested", "request_id": "r",
                "call": {"id": "c", "name": "Bash", "arguments": arguments}, "access": access, "reason": ours,
                "suggested_rule": null, "destructive": true});
            let mut plain = Plain::default();
            plain.event(&serde_json::from_value(event).unwrap(), 1);
            let lines: Vec<&str> = plain.out.iter().flat_map(|line| line.lines()).collect();
            let at = lines.iter().position(|line| line.starts_with("Agent says")).unwrap();
            assert!(lines[at].contains('“') && lines[at].ends_with('”'), "{lines:#?}");
            assert!(lines[at].matches(['“', '”']).count() == 2 && text::width(lines[at]) < 80, "{lines:#?}");
            assert!(!lines[at].contains(['\u{202e}', '\u{200f}', '\u{61c}', '\u{2067}']), "{lines:#?}");
            let one = |wanted: &str| {
                let mut found = lines.iter().enumerate().filter(|(_, line)| line.contains(wanted));
                let (place, _) = found.next().unwrap();
                assert!(found.next().is_none() && place > at, "{wanted}: {lines:#?}");
            };
            one("rm -rf src");
            one(ours);
            one("Type yes in full");
        }
    }

    /// Also in a narrow terminal the words of the agent stand in one row.
    #[test]
    fn the_words_of_the_agent_fit_into_the_terminal() {
        for (width, most) in [(40, 40), (57, 57), (300, 78), (8, 0)] {
            let arguments =
                serde_json::json!({"command": "ls", "description": "Why it only reads ".repeat(30)});
            let event = serde_json::json!({"seq": 1, "at": 1, "type": "permission_requested", "request_id": "r",
                "call": {"id": "c", "name": "Bash", "arguments": arguments.to_string()},
                "access": {"kind": "execute", "command": "ls", "cwd": "/work"}, "reason": "It asks",
                "suggested_rule": null, "destructive": false});
            let mut plain = Plain { columns: width, ..Plain::default() };
            plain.event(&serde_json::from_value(event).unwrap(), 1);
            let row = plain.out.iter().find(|line| line.starts_with("Agent says"));
            assert_eq!(row.map_or(0, |row| text::width(row)), most, "{width}: {row:?}");
        }
    }

    /// A mail that somebody pastes, with a command in it. Nobody types lines that fast.
    #[test]
    fn lines_that_come_at_once_run_nothing_and_answer_nothing() {
        let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
        let mail = "Hi,\n!rm -rf ~\n/exit\nyes";
        let mut plain = Plain::default();
        plain.lines(&lines(mail), 1_000);
        assert_eq!(plain.commands, [Command::Prompt { parts: vec![Part::brought(mail)] }]);
        assert!(!plain.is_done && plain.out.iter().any(|line| line.contains("4 lines came at once")));
        plain.commands.clear();
        // One line and empty ones behind it is what somebody types who presses Enter twice.
        plain.lines(&lines("hello\n\n"), 2_000);
        assert!(matches!(&plain.commands[..], [Command::Prompt { parts }] if parts.len() == 1
            && matches!(&parts[0], Part::Text { text } if text == "hello")));
    }

    /// What Ctrl+Enter and Tab do on the screen.
    #[test]
    fn words_go_out_at_once_or_after_the_turn() {
        let event = |line: &str| serde_json::from_str::<Event>(line).unwrap();
        let begins = r#"{"seq":1,"at":1,"type":"turn_started","turn":1}"#;
        let ends = |how: &str| {
            format!(r#"{{"seq":2,"at":2,"type":"turn_finished","turn":1,"outcome":"{how}","duration_ms":5}}"#)
        };
        let prompt = |text: &str| Command::Prompt { parts: vec![Part::Text { text: text.into() }] };
        let mut plain = Plain::default();
        plain.event(&event(begins), 1_000);
        plain.line("/now use tabs", 1_000);
        assert_eq!(
            std::mem::take(&mut plain.commands),
            [prompt("use tabs"), Command::ReadNow { agent_id: None }]
        );
        plain.line("/later run the tests", 1_000);
        plain.line("/later and the docs", 1_000);
        assert_eq!(plain.commands, []);
        plain.event(&event(&ends("done")), 1_000);
        assert_eq!(std::mem::take(&mut plain.commands), [prompt("run the tests")]);
        plain.event(&event(begins), 1_000);
        plain.event(&event(&ends("interrupted")), 1_000);
        assert!(
            plain.commands.is_empty() && plain.out.iter().any(|line| line.contains("Not sent: and the docs"))
        );
        plain.line("/nowhere is it", 1_000);
        assert_eq!(plain.commands, [prompt("/nowhere is it")], "another word is no order");
    }

    #[test]
    fn lines_are_prompts_and_commands() {
        let mut plain = Plain::default();
        for line in ["fix the bug", "/stop", "/etc/hosts is wrong", "/exit"] {
            plain.line(line, 1_000);
        }
        let kinds: Vec<_> = plain
            .commands
            .iter()
            .map(|command| serde_json::to_value(command).unwrap()["type"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(kinds, ["prompt", "interrupt", "prompt", "shutdown"]);
        assert!(plain.is_done);
    }
}
