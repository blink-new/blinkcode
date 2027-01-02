//! Calls that take long: in the background, and as a job of the server.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_api::{AgentRequest, SessionHost, ToolError, ToolOutput};
use blinkcode_protocol::{Question, Todo, ToolSpec};
use serde_json::json;
use support::{Bench, nothing::context_in, text};
use tokio::sync::{Notify, mpsc};

/// A session that takes notes about work in the background.
#[derive(Default)]
struct Notes {
    started: Mutex<Vec<(String, String)>>,
    ended: Mutex<Vec<(String, String, bool)>>,
    /// The person wants nobody to wait for the call any longer.
    sent_away: Notify,
}

#[async_trait::async_trait]
impl SessionHost for Notes {
    async fn ask(&self, _: Vec<Question>) -> Result<Vec<String>, ToolError> {
        unreachable!()
    }
    fn set_todos(&self, _: Vec<Todo>) {}
    async fn propose_plan(&self, _: String) -> Result<ToolOutput, ToolError> {
        unreachable!()
    }
    async fn run_agent(&self, _: AgentRequest) -> Result<ToolOutput, ToolError> {
        unreachable!()
    }
    async fn load_skill(&self, _: &str, _: &str) -> Result<ToolOutput, ToolError> {
        unreachable!()
    }
    fn find_tools(&self, _: &str) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn is_listed(&self, _: &str) -> bool {
        false
    }
    async fn sent_to_background(&self, _: &str) {
        self.sent_away.notified().await;
    }
    fn background_started(&self, id: &str, title: &str) {
        self.started.lock().unwrap().push((id.into(), title.into()));
    }
    fn background_event(&self, id: &str, note: String, ended: bool) {
        self.ended.lock().unwrap().push((id.into(), note, ended));
    }
}

/// CC-808
#[tokio::test]
async fn a_long_call_goes_on_in_the_background() {
    let bench = Bench::with(&["good"], |options| options.background_after = Some(Duration::from_millis(300)));
    bench.connected("good").await;
    let slow = bench.tool("mcp__good__wait_for");
    let sign = bench.path("sign");
    let notes = Arc::new(Notes::default());
    // Both calls have the same id, as two agents can make them with a model that counts from zero.
    let other = bench.path("other");
    for (number, file) in [(1, &sign), (2, &other)] {
        let context = context_in(bench.cancel.clone(), mpsc::unbounded_channel().0, notes.clone());
        let output = slow.run(json!({"file": file}), context).await.unwrap();
        assert!(text(&output.content).contains(&format!("in the background as mcp_{number}.")));
        let started = notes.started.lock().unwrap().pop().unwrap();
        assert_eq!(started, (format!("mcp_{number}"), format!("good › wait_for {}", file.display())));
    }
    // The person interrupts the turn. The call is no longer part of it.
    bench.cancel.cancel();
    assert!(notes.ended.lock().unwrap().is_empty());
    std::fs::write(&sign, "").unwrap();
    support::until("the call is done", || !notes.ended.lock().unwrap().is_empty()).await;
    let (id, note, ended) = notes.ended.lock().unwrap()[0].clone();
    assert!(id == "mcp_1" && ended && note.ends_with("done"), "{note}");
    std::fs::write(&other, "").unwrap();
    support::until("the other is done too", || notes.ended.lock().unwrap().len() == 2).await;
    assert_eq!(notes.ended.lock().unwrap()[1].0, "mcp_2");
}

/// F-0202, F-0630: ctrl+b, or a message that doesn't wait, and its time isn't up.
#[tokio::test]
async fn a_call_goes_to_the_background_by_hand() {
    let bench = Bench::with(&["good"], |options| options.background_after = None);
    bench.connected("good").await;
    let (slow, sign) = (bench.tool("mcp__good__wait_for"), bench.path("sign"));
    let notes = Arc::new(Notes::default());
    notes.sent_away.notify_one();
    let context = context_in(bench.cancel.clone(), mpsc::unbounded_channel().0, notes.clone());
    let output = slow.run(json!({"file": &sign}), context).await.unwrap();
    assert!(
        text(&output.content)
            .contains("doesn't want to wait for it, so it goes on in the background as mcp_1")
    );
    std::fs::write(&sign, "").unwrap();
    support::until("the call is done", || !notes.ended.lock().unwrap().is_empty()).await;
}

/// CC-809, CX-195: the server does the work as a job and is asked how far it is.
#[tokio::test]
async fn a_job_of_the_server_is_followed_to_its_end() {
    let bench = Bench::new(&["modern"]);
    bench.connected("modern").await;
    let (live, mut shown) = mpsc::unbounded_channel();
    let job = bench.tool("mcp__modern__job");
    let output = bench.run_live(&job, json!({}), live).await.unwrap();
    assert_eq!(text(&output.content), "job done");
    assert_eq!(shown.recv().await.as_deref(), Some("half way\n"));

    *bench.person.form.lock().unwrap() = json!({"name": "Ada"}).as_object().cloned();
    assert_eq!(bench.ok("mcp__modern__job", json!({"end": "ask"})).await, "job done");
    assert!(bench.log("modern").contains(r#"told {"q":{"action":"accept","content":{"name":"Ada"}}}"#));
    assert_eq!(bench.person.forms.lock().unwrap().len(), 1, "asked once, though the server said it twice");

    assert_eq!(bench.err("mcp__modern__job", json!({"end": "fail"})).await, "its job failed: no disk");

    let cancel = bench.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        cancel.cancel();
    });
    assert!(bench.err("mcp__modern__job", json!({"end": "never"})).await.starts_with("interrupted"));
    support::until("the server heard it", || bench.log("modern").contains("tasks/cancel")).await;
}
