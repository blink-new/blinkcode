//! Somebody at the screen, without a terminal: what they see, and what is sent.

#![allow(dead_code, reason = "not every test file needs all of it")]
#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

use blinkcode_protocol::{Command, Event};
use blinkcode_tui::{App, Code, Input, Key, Options, Screen};
use serde_json::{Value, json};

/// Somebody at the screen, with a clock of their own.
pub struct Person {
    pub app: App,
    pub now: u64,
    seq: u64,
    pub size: (usize, usize),
}

impl Person {
    pub fn new() -> Self {
        let options = Options { model: "a/big".into(), still: true, ..Options::default() };
        let mut person = Self { app: App::new(options), now: 1_000, seq: 0, size: (90, 24) };
        person.sees(None, json!({"type": "model_changed", "model": "a/big"}));
        person
    }

    /// With a turn of the main agent, and agents that began in it.
    pub fn with_agents(count: usize) -> Self {
        let mut person = Self::new();
        person.sees(None, json!({"type": "turn_started", "turn": 1}));
        person.sees(None, message("user", "split the work"));
        for n in 1..=count {
            person.starts(&format!("a{n}"), &format!("agent {n}"), &format!("part {n} of the work"));
        }
        person
    }

    pub fn starts(&mut self, id: &str, name: &str, task: &str) {
        self.sees(
            None,
            json!({"type": "agent_started", "id": id, "name": name, "model": "b/small", "task": task}),
        );
    }

    pub fn sees(&mut self, agent: Option<&str>, mut body: Value) {
        self.seq += 1;
        self.now += 10;
        (body["seq"], body["at"]) = (self.seq.into(), self.now.into());
        if let Some(id) = agent {
            body["agent_id"] = id.into();
        }
        self.app.event(serde_json::from_value::<Event>(body).unwrap());
        self.app.set_time(self.now);
    }

    /// The number of the event that came last.
    pub fn last_event(&self) -> u64 {
        self.seq
    }

    pub fn asks(&mut self, agent: Option<&str>, id: &str, command: &str) {
        self.sees(
            agent,
            json!({"type": "permission_requested", "request_id": id, "reason": "no rule",
                "call": {"id": id, "name": "Bash", "arguments": "{}"},
                "access": {"kind": "execute", "command": command, "cwd": "/work/shop"}}),
        );
    }

    pub fn turn_ends(&mut self) {
        self.sees(None, json!({"type": "turn_finished", "turn": 1, "outcome": "done", "duration_ms": 9_000}));
    }

    pub fn waits(&mut self, ms: u64) {
        self.now += ms;
        self.app.set_time(self.now);
    }

    pub fn screen(&mut self) -> String {
        let mut screen = Screen::new(self.size.0, self.size.1);
        self.app.draw(&mut screen);
        self.app.shown();
        screen.text()
    }

    pub fn press(&mut self, key: impl Into<Key>) -> String {
        self.waits(100);
        self.app.input(Input::Key(key.into()));
        self.screen()
    }

    pub fn ctrl(&mut self, letter: char) -> String {
        self.press(Key { ctrl: true, ..Key::new(Code::Char(letter)) })
    }

    pub fn types(&mut self, text: &str) -> String {
        text.chars().for_each(|letter| drop(self.press(Code::Char(letter))));
        self.screen()
    }

    pub fn sent(&mut self) -> Vec<Command> {
        self.app.take_commands()
    }
}

pub fn message(role: &str, text: &str) -> Value {
    json!({"type": "message_added", "message": {"role": role, "parts": [{"type": "text", "text": text}]}})
}

pub fn allowed(id: &str) -> Vec<Command> {
    vec![Command::Permission { request_id: id.into(), decision: blinkcode_protocol::Decision::Allow }]
}

/// The pictures hold a mark where our version stands, or each release would need new ones.
pub fn of_any_version(text: &str) -> String {
    // As wide as it was, so that nothing else moves.
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    // It ends at the edge, so a longer one begins further left. The picture stays the same.
    text.replace(version, &format!("{:>1$}", "vvvvvv", version.len()))
}
