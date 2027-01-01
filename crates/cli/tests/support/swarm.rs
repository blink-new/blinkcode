//! A program that is spoken to line by line while a swarm runs, and what the agents of one do.

use std::time::Duration;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
};

use super::*;

pub const TALK: [&str; 5] = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
pub const LEAD: &str = "You split one large job";
pub const REVIEWER: &str = "There is only this one look";

/// The program, spoken to line by line.
pub struct Program {
    pub child: Child,
    pub stdin: ChildStdin,
    pub lines: Lines<BufReader<ChildStdout>>,
    pub seen: Vec<Value>,
}

impl Program {
    pub fn start(stage: &Stage, more: &[&str]) -> Self {
        let mut command = stage.command(&[&TALK, more].concat());
        let mut child = command.stdin(std::process::Stdio::piped()).spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { stdin: child.stdin.take().unwrap(), child, lines, seen: Vec::new() }
    }

    pub async fn order(&mut self, order: &str, more: Value) {
        let mut line = json!({"type": "swarm", "order": order});
        line.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.say(&line.to_string()).await;
    }

    pub async fn say(&mut self, line: &str) {
        self.stdin.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }

    /// Reads on until an event fits, and gives it.
    pub async fn until(&mut self, what: &str, fits: impl Fn(&Value) -> bool) -> Value {
        let read = async {
            loop {
                let line = self.lines.next_line().await.unwrap().expect("the program is still there");
                let event: Value = serde_json::from_str(&line).unwrap();
                self.seen.push(event.clone());
                if fits(&event) {
                    return event;
                }
            }
        };
        match tokio::time::timeout(HANGS, read).await {
            Ok(event) => event,
            Err(_) => panic!("no {what} in {HANGS:?}: {:#?}", steps(&self.seen)),
        }
    }

    pub async fn step(&mut self, step: &str) -> Value {
        self.until(step, |event| event["type"] == "swarm" && event["step"] == step).await
    }

    pub async fn step_of(&mut self, step: &str, task: &str) -> Value {
        let fits = |event: &Value| event["type"] == "swarm" && event["step"] == step && event["task"] == task;
        self.until(&format!("{step} of {task}"), fits).await
    }

    /// Nothing more is said, so the program ends in order.
    pub async fn end(self) {
        let Self { mut child, stdin, .. } = self;
        drop(stdin);
        tokio::time::timeout(HANGS, child.wait()).await.expect("the program ends").unwrap();
    }

    /// Asks for a plan and says yes to it.
    pub async fn begin(&mut self) {
        self.order("plan", json!({"job": "Write all"})).await;
        let plan = self.step("proposed").await["plan"].clone();
        self.order("start", json!({"plan": plan})).await;
        self.step("started").await;
    }
}

pub fn steps(events: &[Value]) -> Vec<String> {
    let steps = events.iter().filter(|event| event["type"] == "swarm" || event["type"] == "notice");
    let told = |event: &Value| {
        let words = ["text", "reason", "output"].map(|name| event[name].as_str().unwrap_or_default());
        format!("{} {} {}", event["step"], event["task"], words.concat())
    };
    steps.map(told).collect()
}

/// Parts that each write `<name>.txt`, where the check looks for `good`.
pub fn proposes(stage: &Stage, names: &[&str]) {
    let tasks: Vec<Value> = names
        .iter()
        .map(|name| {
            json!({"name": name, "goal": format!("Write {name}."), "files": [format!("{name}.txt")],
                   "check": format!("grep -q good {name}.txt")})
        })
        .collect();
    proposes_these(stage, &tasks);
}

pub fn proposes_these(stage: &Stage, tasks: &[Value]) {
    stage.model.answer_to(LEAD, Reply::tool_calls(&[("p1", "ProposePlan", json!({"tasks": tasks}))]));
    let nothing = json!({"findings": [], "summary": "Fine."});
    stage.model.answer_to(REVIEWER, Reply::tool_calls(&[("f1", "ReportFindings", nothing)]));
}

pub fn does(stage: &Stage, name: &str, replies: impl IntoIterator<Item = Reply>) {
    stage.model.answer_conversation(&format!("# Your part: {name}\n"), replies);
}

pub fn runs(command: &str) -> Reply {
    Reply::tool_calls(&[("c1", "Bash", json!({"command": command}))])
}

pub fn writes(name: &str) -> Reply {
    let input = json!({"file_path": format!("{name}.txt"), "content": "good\n"});
    Reply::tool_calls(&[("w1", "Write", input)])
}

/// Runs until the test opens this gate, a file outside the project.
pub fn waits(stage: &Stage, gate: &str) -> Reply {
    let home = stage.home.path().display();
    // It outlives a program that is killed, and must not outlive the test.
    let command = format!("until [ -e '{home}/{gate}' ] || [ ! -d '{home}' ]; do sleep 0.02; done");
    Reply::tool_calls(&[("b1", "Bash", json!({"command": command}))])
}

pub fn open(stage: &Stage, gate: &str) {
    std::fs::write(stage.home.path().join(gate), "").unwrap();
}

pub fn requests_of(stage: &Stage, name: &str) -> Vec<Value> {
    let words = format!("# Your part: {name}\n");
    let holds = |request: &Value| {
        let messages = request["messages"].as_array().unwrap();
        messages.iter().any(|message| text_of(message).contains(&words))
    };
    stage.asked().into_iter().filter(holds).collect()
}

/// Waits for something on the disk.
pub async fn until(fits: impl Fn() -> bool) {
    let look = async {
        while !fits() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(HANGS, look).await.expect("it never came to that");
}

/// A server that writes into its copy again and again. It makes the folder anew when that is gone.
pub fn serves(name: &str) -> Reply {
    let command =
        format!("here=$PWD; while true; do mkdir -p $here; touch $here/{name}.beat; sleep 0.02; done");
    Reply::tool_calls(&[("s1", "Bash", json!({"command": command, "run_in_background": true}))])
}
