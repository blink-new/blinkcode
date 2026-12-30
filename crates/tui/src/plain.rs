//! Everything in plain lines, for screen readers and for terminals that can't show a screen.
//!
//! Text is only ever added at the end, and every state is said in words. The terminal's own
//! line editing takes the input.

use std::{
    io::{self, BufRead, Write},
    thread,
    time::{Duration, Instant},
};

use blinkcode_protocol::{
    Command, Decision, Event, EventBody, Message, Part, PermissionMode, PlanAnswer, Role, Swarm, SwarmOrder,
    SwarmStep,
    access::RuleScope,
    event::{Question, TurnOutcome},
};

use crate::{
    commands::{self, Asked, BUILTINS},
    format, plan,
    question::{Asker, Permission},
    swarm,
    terminal::{Arrived, Ended, Inbox},
    text,
    transcript::{describe, one_line},
    trust,
};

/// An answer that was begun before the question could be read isn't one.
const TOO_SOON_MS: u64 = 500;

#[derive(Debug)]
enum Waiting {
    Permission(Box<Permission>),
    Questions { request_id: String, questions: Vec<Question>, answers: Vec<String> },
    Plan { request_id: String, lines: Vec<String> },
}

/// What has been said, and what is waited for. No input or output of its own.
#[derive(Debug, Default)]
pub struct Plain {
    waiting: Vec<Waiting>,
    asked_at: u64,
    titles: Vec<(String, String)>,
    out: Vec<String>,
    commands: Vec<Command>,
    dollars: f64,
    last_answer: String,
    is_done: bool,
    swarm: Option<Swarm>,
    forbidden_modes: Vec<PermissionMode>,
}

impl Plain {
    fn say(&mut self, text: impl Into<String>) {
        self.out.push(text.into());
    }

    pub fn event(&mut self, event: &Event, now: u64) {
        Swarm::follow(&mut self.swarm, event);
        let who =
            event.agent_id.as_deref().map(|id| format!("Agent {}: ", text::exact(id))).unwrap_or_default();
        match &event.body {
            EventBody::MessageAdded { message } if message.role == Role::Assistant => {
                self.answer(&who, message);
            }
            EventBody::ToolStarted { call, title, .. } => {
                let (verb, object) = describe(call, title);
                self.say(format!("{who}{verb}: {object}"));
                self.titles.push((call.id.clone(), format!("{verb} {object}")));
            }
            EventBody::ToolFinished { call_id, result, duration_ms, .. } => {
                let at = self.titles.iter().position(|(id, _)| id == call_id);
                let title = at.map(|at| self.titles.remove(at).1).unwrap_or_default();
                if result.is_error {
                    self.say(format!("{who}Failed: {title}"));
                } else if *duration_ms > 5_000 {
                    self.say(format!("{who}Done after {}: {title}", format::elapsed(*duration_ms)));
                }
            }
            EventBody::PermissionRequested {
                request_id,
                call,
                access,
                reason,
                suggested_rule,
                destructive,
            } => {
                let permission = Permission {
                    request_id: request_id.clone(),
                    agent: event.agent_id.clone().map(|id| Asker { name: id.clone(), id }),
                    call: call.clone(),
                    access: access.clone(),
                    reason: reason.clone(),
                    rule: suggested_rule.clone(),
                    destructive: *destructive,
                    may_free_edits: false,
                    preview: None,
                };
                self.waiting.push(Waiting::Permission(Box::new(permission)));
                self.ask_first(now, 1);
            }
            EventBody::QuestionAsked { request_id, questions } if !questions.is_empty() => {
                let (request_id, questions) = (request_id.clone(), questions.clone());
                self.waiting.push(Waiting::Questions { request_id, questions, answers: Vec::new() });
                self.ask_first(now, 1);
            }
            EventBody::PlanProposed { request_id, plan } => {
                let mut lines = vec!["The plan:".to_owned()];
                lines.extend(text::prose(plan.trim()).lines().map(str::to_owned));
                self.waiting.push(Waiting::Plan { request_id: request_id.clone(), lines });
                self.ask_first(now, 1);
            }
            EventBody::PlanAnswered { request_id, .. }
            | EventBody::PermissionResolved { request_id, .. }
            | EventBody::QuestionAnswered { request_id, .. } => {
                let before = self.waiting.len();
                self.waiting.retain(|waiting| waiting.id() != request_id);
                if self.waiting.len() < before {
                    self.say("The question has ended.");
                    self.ask_first(now, self.waiting.len());
                }
            }
            EventBody::UsageUpdated { cost, .. } => self.dollars += cost.map_or(0.0, |cost| cost.usd),
            EventBody::Retrying { attempt, max_attempts, reason, .. } => {
                self.say(format!("Trying again, {attempt} of {max_attempts}: {}", text::exact(reason)));
            }
            EventBody::AgentStarted { name, task, .. } => {
                self.say(format!("Agent {} starts: {}", text::exact(name), text::prose(task)));
            }
            EventBody::AgentFinished { id, ok, summary } => {
                let how = if *ok { "is done" } else { "failed" };
                self.say(format!("Agent {} {how}: {}", text::exact(id), text::prose(summary)));
            }
            EventBody::Swarm(step) => self.swarm_step(step),
            EventBody::Notice { text } => self.say(text::prose(text)),
            EventBody::Error { message, url, .. } => {
                let more = url.as_ref().map(|url| format!(" {url}")).unwrap_or_default();
                self.say(format!("Error: {}{more}", text::prose(message)));
            }
            EventBody::Rewound { files, .. } => {
                self.say(format!("{} back.", format::plural(files.len(), "file is", "files are")));
            }
            EventBody::RewindPlanned { plan } => {
                self.say(format!(
                    "Undo would bring back {}. {} stay because you changed them, {} can't come back.",
                    format::plural(plan.file_count as usize, "file", "files"),
                    plan.conflicts.len(),
                    plan.uncovered.len()
                ));
                self.commands.push(Command::Rewind {
                    to_event: plan.to_event,
                    files: true,
                    conversation: true,
                    overwrite: Vec::new(),
                });
            }
            EventBody::TurnReceipt { receipt, .. } => {
                for check in &receipt.checks {
                    let word = if check.exit_code == 0 { "Proved" } else { "Failed" };
                    self.say(format!("{word}: {}, exit {}", one_line(&check.command), check.exit_code));
                }
                for claim in &receipt.unproved {
                    self.say(format!("Not proved: {}", text::prose(claim)));
                }
            }
            EventBody::TurnFinished { outcome, duration_ms, .. } => {
                let how = match outcome {
                    TurnOutcome::Done => "Finished",
                    TurnOutcome::Interrupted => "Stopped",
                    TurnOutcome::Failed => "Failed",
                    TurnOutcome::TurnLimit => "Stopped at the turn limit",
                    TurnOutcome::BudgetLimit => "Stopped at the budget",
                };
                let (took, spent) = (format::took(*duration_ms), format::dollars(self.dollars));
                self.say(format!("{how} after {took}. {spent} so far. Your turn."));
            }
            _ => {}
        }
    }

    fn swarm_wish(&mut self, wish: swarm::Wish) {
        let plan = self.swarm.as_ref().map(|swarm| swarm.plan.clone()).unwrap_or_default();
        match wish {
            swarm::Wish::Order(order) => self.commands.push(Command::Swarm(order)),
            swarm::Wish::Start(text) => match swarm::from_text(&text, &plan) {
                Ok(plan) => self.commands.push(Command::Swarm(SwarmOrder::Start { plan })),
                Err(why) => self.say(why),
            },
            swarm::Wish::Look => {
                let state = self.swarm.as_ref().and_then(swarm::in_short).map(|(words, _)| words);
                self.say(state.unwrap_or_else(|| "No swarm is open. /swarm and a job plans one.".into()));
            }
            swarm::Wish::Wrong(why) => self.say(why),
        }
    }

    /// Every part is told here, because there is no list to look at.
    fn swarm_step(&mut self, step: &SwarmStep) {
        let Some(swarm) = &self.swarm else { return };
        let words = match step {
            SwarmStep::Proposed { plan } => {
                let text = swarm::to_text(plan);
                let plan = text.lines().skip(2).collect::<Vec<_>>().join("\n");
                Some(format!(
                    "A plan for the swarm waits for you.\n{plan}\n/swarm start starts it, /swarm discard leaves it."
                ))
            }
            SwarmStep::TaskLanded { task, .. } => {
                let landed = swarm.count(blinkcode_protocol::swarm::TaskState::Landed);
                Some(format!("{task} has landed, {landed} of {}.", swarm.plan.tasks.len()))
            }
            SwarmStep::TaskReturned { task, reason, .. } => {
                Some(format!("{task} did not land: {}.", text::prose(reason)))
            }
            SwarmStep::WouldLose { what } => Some(format!(
                "This would be lost: {}. /swarm discard yes deletes it.",
                text::exact(&what.join(", "))
            )),
            step => swarm::told(step, swarm).map(|(words, _)| words),
        };
        if let Some(words) = words {
            self.say(words);
        }
    }

    fn answer(&mut self, who: &str, message: &Message) {
        let words = message.plain_text();
        if !words.trim().is_empty() {
            self.say(format!("{who}{}", text::prose(words.trim())));
            self.last_answer = words;
        }
    }

    /// Say the first question, when the one that was first is gone or there was none.
    fn ask_first(&mut self, now: u64, count: usize) {
        if self.waiting.len() != count {
            return;
        }
        let Some(first) = self.waiting.first() else { return };
        let lines = match first {
            Waiting::Permission(permission) => permission.in_words(),
            Waiting::Questions { questions, answers, .. } => in_words(&questions[answers.len()]),
            Waiting::Plan { lines, .. } => {
                let mut lines = lines.clone();
                lines.push(self.how_to_answer_a_plan());
                lines
            }
        };
        self.asked_at = now;
        self.out.extend(lines);
    }

    /// A line the person entered.
    pub fn line(&mut self, line: &str, now: u64) {
        let line = line.trim();
        let Some(first) = self.waiting.first_mut() else { return self.prompt(line) };
        if now.saturating_sub(self.asked_at) < TOO_SOON_MS {
            return self.say("That came before the question. Please answer it now.");
        }
        match first {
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
            return self.commands.push(Command::Interrupt);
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
                    for builtin in BUILTINS {
                        self.say(format!("/{} {}: {}", builtin.name, builtin.argument, builtin.description));
                    }
                    return;
                }
                Asked::Usage => return self.say(format!("{} so far.", format::dollars(self.dollars))),
                Asked::Swarm(wish) => return self.swarm_wish(wish),
                Asked::Wrong(why) => return self.say(why),
                Asked::Copy
                | Asked::Redo
                | Asked::Plan
                | Asked::Agents
                | Asked::Trust
                | Asked::Switch(_)
                | Asked::Theme(_)
                | Asked::Status
                | Asked::Changes(_)
                | Asked::Keys(_) => {
                    return self.say("This needs the full screen.");
                }
                Asked::Unknown => {}
            }
        }
        self.commands.push(Command::Prompt { parts: vec![Part::Text { text: line.to_owned() }] });
    }
}

impl Waiting {
    fn id(&self) -> &String {
        match self {
            Self::Permission(permission) => &permission.request_id,
            Self::Questions { request_id, .. } | Self::Plan { request_id, .. } => request_id,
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

impl Permission {
    /// The whole question, with everything that would run or change.
    fn in_words(&self) -> Vec<String> {
        let mut lines = vec![format!("Permission needed: {}", self.title(400, 0).text.trim())];
        let mut subject = Vec::new();
        self.subject(100_000, &mut subject);
        lines.extend(subject.iter().map(|line| line.text.trim_end().to_owned()));
        let mut facts = Vec::new();
        self.facts(100_000, &mut facts);
        lines.extend(facts.iter().map(|line| line.text.clone()));
        lines.push(self.how_to_answer());
        lines
    }

    fn how_to_answer(&self) -> String {
        match self.lasting_rule() {
            // One letter isn't enough for what can do harm.
            _ if self.is_risky() => "Type yes in full to allow it once, or no.".to_owned(),
            Some(rule) => {
                format!("Type yes to allow it once, always to allow {rule} in this project, or no.")
            }
            None => "Type yes to allow it once, or no.".to_owned(),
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
    forbidden_modes: Vec<PermissionMode>,
    mut send: impl FnMut(Command),
) -> io::Result<Ended> {
    let lines = inbox.clone();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            match line {
                Ok(line) => lines.line(line),
                Err(_) => break,
            }
        }
        lines.no_more_lines();
    });
    let mut plain = Plain { forbidden_modes, ..Plain::default() };
    plain.say("Blink Code. Type what you want done and press enter. /help lists the commands.");
    let begun = Instant::now();
    let mut out = io::stdout();
    loop {
        for text in plain.out.drain(..) {
            writeln!(out, "{text}")?;
        }
        out.flush()?;
        plain.commands.drain(..).for_each(&mut send);
        if plain.is_done {
            return Ok(Ended::Left);
        }
        let batch = inbox.take_plain(Duration::from_secs(3_600));
        let now = begun.elapsed().as_millis() as u64 + TOO_SOON_MS;
        for event in batch.events {
            plain.event(&event, now);
        }
        for line in batch.lines {
            plain.line(&line, now);
        }
        for message in batch.system {
            if let Arrived::Held(held) = message
                && !held.things.is_empty()
            {
                plain.say(trust::notice(&held));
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
