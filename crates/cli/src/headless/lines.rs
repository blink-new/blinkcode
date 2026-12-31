//! What another program says over stdin: one JSON object a line, in our form or in the one
//! scripts for Claude Code write.

use std::{collections::VecDeque, io::BufRead, thread};

use blinkcode_protocol::{Command, Part};
use serde_json::Value;
use tokio::sync::mpsc;

use super::own_command;

/// One line, understood.
#[derive(Debug, PartialEq)]
pub struct Order {
    pub command: Command,
    /// As it was sent, for those who want it back.
    pub line: Value,
}

/// What came in.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Order(Box<Order>),
    /// It waits for its turn, and maybe that is now.
    Kept,
    /// The line makes no sense.
    Wrong(String),
    /// The other side has closed the pipe.
    End,
}

/// The lines, and the prompts among them that wait for their turn.
///
/// `{"type":"prompt"}` is read by the model as soon as it can, also in the middle of its work.
/// `{"type":"user"}` gets a turn and a result of its own, and what comes behind it stays behind.
#[derive(Default)]
pub struct Lines {
    received: Option<mpsc::Receiver<String>>,
    waiting: VecDeque<Order>,
}

impl Lines {
    pub fn read() -> Self {
        let (lines, received) = mpsc::channel(16);
        thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { return };
                if !line.trim().is_empty() && lines.blocking_send(line).is_err() {
                    return;
                }
            }
        });
        Self { received: Some(received), waiting: VecDeque::new() }
    }

    /// Whether somebody can still say something.
    pub fn is_open(&self) -> bool {
        self.received.is_some()
    }

    /// Whether something waits until the session has nothing to do.
    pub fn has_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn next_waiting(&mut self) -> Option<Order> {
        self.waiting.pop_front()
    }

    /// It was not its turn yet.
    pub fn wait_again(&mut self, order: Option<Order>) {
        if let Some(order) = order {
            self.waiting.push_front(order);
        }
    }

    /// The next line. Can be dropped and called again without losing one.
    pub async fn next(&mut self) -> Heard {
        let Some(received) = &mut self.received else { return Heard::End };
        let Some(line) = received.recv().await else {
            self.received = None;
            return Heard::End;
        };
        match read(&line) {
            Err(problem) => Heard::Wrong(problem),
            Ok((order, is_own_turn)) if is_own_turn || self.has_waiting() && !is_urgent(&order.command) => {
                self.waiting.push_back(order);
                Heard::Kept
            }
            Ok((order, _)) => Heard::Order(order.into()),
        }
    }
}

/// These speak about what runs now.
fn is_urgent(command: &Command) -> bool {
    matches!(
        command,
        Command::Interrupt
            | Command::Prompt { .. }
            | Command::Context
            | Command::Usage
            | Command::Stop { .. }
            | Command::ToBackground { .. }
            | Command::Beside { .. }
            | Command::Permission { .. }
            | Command::Answer { .. }
            | Command::AnswerPlan { .. }
            | Command::Shutdown
    )
}

/// A line, and whether it is a prompt with a turn of its own.
fn read(line: &str) -> Result<(Order, bool), String> {
    let line: Value =
        serde_json::from_str(line).map_err(|error| format!("A line on stdin is not valid JSON: {error}"))?;
    if line["type"] != "user" {
        let command = serde_json::from_value(line.clone())
            .map_err(|error| format!("A line on stdin is no command: {error}"))?;
        return Ok((Order { command, line }, false));
    }
    let command = match &line["message"]["content"] {
        Value::String(text) => match own_command(text) {
            Some(command) => command,
            None => Command::Prompt { parts: vec![Part::Text { text: text.clone() }] },
        },
        Value::Array(blocks) => {
            Command::Prompt { parts: blocks.iter().map(read_block).collect::<Result<_, _>>()? }
        }
        _ => return Err("A user message on stdin has no content.".into()),
    };
    Ok((Order { command, line }, true))
}

fn read_block(block: &Value) -> Result<Part, String> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let part = match block["type"].as_str() {
        Some("text") => text(&block["text"]).map(|text| Part::Text { text }),
        Some("image") => text(&block["source"]["media_type"])
            .zip(text(&block["source"]["data"]))
            .map(|(media_type, data)| Part::Image { media_type, data }),
        _ => None,
    };
    part.ok_or_else(|| "A user message on stdin has a part that is neither text nor a picture.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(text: &str) -> Command {
        Command::Prompt { parts: vec![Part::Text { text: text.into() }] }
    }

    /// CC-043
    #[test]
    fn lines_can_be_ours_or_those_of_claude_code() {
        let ours = r#"{"type":"prompt","parts":[{"type":"text","text":"hi"}]}"#;
        let theirs = r#"{"type":"user","message":{"role":"user","content":"hi"}}"#;
        let blocks = r#"{"type":"user","message":{"content":[{"type":"text","text":"hi"}]}}"#;
        for (line, own_turn) in [(ours, false), (theirs, true), (blocks, true)] {
            let (order, is_own_turn) = read(line).unwrap();
            assert_eq!((order.command, is_own_turn), (prompt("hi"), own_turn), "{line}");
        }
        assert_eq!(read(r#"{"type":"interrupt"}"#).unwrap().0.command, Command::Interrupt);
        for wrong in ["{", r#"{"type":"dance"}"#, r#"{"type":"user"}"#, "7"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[tokio::test]
    async fn what_comes_behind_a_prompt_waits_with_it_and_an_interrupt_does_not() {
        let (send, received) = mpsc::channel(9);
        let mut lines = Lines { received: Some(received), ..Lines::default() };
        let user = |text: &str| format!(r#"{{"type":"user","message":{{"content":"{text}"}}}}"#);
        let mode = r#"{"type":"set_permission_mode","mode":"plan"}"#;
        for line in [mode, &user("one"), mode, &user("two"), r#"{"type":"interrupt"}"#] {
            send.send(line.to_owned()).await.unwrap();
        }
        drop(send);
        let mut at_once = Vec::new();
        loop {
            match lines.next().await {
                Heard::Order(order) => at_once.push(order.line["type"].as_str().unwrap().to_owned()),
                Heard::Kept => {}
                Heard::Wrong(problem) => panic!("{problem}"),
                Heard::End => break,
            }
        }
        assert_eq!(at_once, ["set_permission_mode", "interrupt"]);
        let first = lines.next_waiting();
        lines.wait_again(first);
        let mut later = Vec::new();
        while let Some(order) = lines.next_waiting() {
            later.push(order.command);
        }
        let plan = Command::SetPermissionMode { mode: blinkcode_protocol::PermissionMode::Plan };
        assert_eq!(later, [prompt("one"), plan, prompt("two")]);
    }
}
