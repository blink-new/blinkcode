//! The program that records real answers, against a scripted gateway: what it writes, and what
//! it never does.
#![allow(clippy::unwrap_used)]

mod support;

use blinkcode_models::decode;
use blinkcode_protocol::FinishReason;
use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use support::{Answer, recorder, scrub::Scrubber};

const KEY: &str = "blnk_ak_TESTTESTTESTTESTTESTTEST";

fn events(events: &[Value]) -> Reply {
    let text: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
    Reply::recorded(format!(": gateway wrk_secret_9\n\n{text}"))
}

/// Two turns in each form, with what an account leaves in them.
fn script() -> [Reply; 6] {
    let left = json!({"credits": 812.5, "notice": "wrk_secret_9 has 812.5 left", "paid_with": "plan"});
    let arguments = r#"{"file_path":"note.txt"}"#;
    let chat = |delta: Value, reason: Value| {
        json!({"id": "chatcmpl-secret77", "created": 1_798_640_773, "choices": [{"index": 0, "delta": delta, "finish_reason": reason}],
            "account": left, "generationId": "gen-secret88"})
    };
    let call =
        json!({"index": 0, "id": "call_secret_1", "function": {"name": "Read", "arguments": arguments}});
    let item = json!({"type": "function_call", "id": "fc_secret_2", "call_id": "call_secret_3", "name": "Read", "arguments": arguments});
    let done = |output: Value| {
        json!({"type": "response.completed", "response": {"id": "resp_secret_4", "status": "completed",
            "safety_identifier": "user-secret-5", "output": output, "usage": {"input_tokens": 9, "output_tokens": 2, "cost": 0.01}}})
    };
    let block = |index: u64, block: Value| json!({"type": "content_block_start", "index": index, "content_block": block});
    let end = |reason: &str| json!({"type": "message_delta", "delta": {"stop_reason": reason}, "usage": {"output_tokens": 2}});
    [
        events(&[
            chat(json!({"reasoning": "First the file."}), Value::Null),
            chat(json!({"tool_calls": [call]}), Value::Null),
            chat(json!({}), json!("tool_calls")),
        ]),
        events(&[chat(json!({"content": "Red, heron."}), json!("stop"))]),
        events(&[
            json!({"type": "response.output_item.done", "output_index": 0, "item": {"type": "reasoning", "id": "rs_secret_6",
                "summary": [], "encrypted_content": "c2VjcmV0LWVuY3J5cHRlZA"}}),
            json!({"type": "response.output_item.done", "output_index": 1, "item": item}),
            done(json!([])),
        ]),
        events(&[
            json!({"type": "response.output_text.delta", "output_index": 0, "delta": "Red, heron."}),
            done(json!([])),
        ]),
        events(&[
            json!({"type": "message_start", "message": {"id": "msg_secret_7", "model": "m", "usage": {"input_tokens": 9}}}),
            block(0, json!({"type": "tool_use", "id": "toolu_secret_8", "name": "Read", "input": {}})),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": arguments}}),
            json!({"type": "content_block_stop", "index": 0}),
            end("tool_use"),
            json!({"type": "message_stop"}),
        ]),
        events(&[
            block(0, json!({"type": "text", "text": "Red, heron."})),
            end("end_turn"),
            json!({"type": "message_stop"}),
        ]),
    ]
}

#[tokio::test]
async fn six_calls_become_six_files_without_anything_of_the_account() {
    let gateway = FakeModel::start(script()).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let address = format!("{}/api/v1/ai", gateway.url());
    recorder::record(&address, KEY, folder.path(), &|_| {}).await.unwrap();

    let requests = gateway.requests();
    assert_eq!(requests.len(), 6);
    assert!(requests.iter().all(|request| request.header("authorization") == Some(&format!("Bearer {KEY}"))));
    for request in requests.iter().step_by(2) {
        assert!(request.body.to_string().contains("iVBORw0KGgo"), "the picture is in {}", request.path);
    }
    for (name, format, model) in recorder::FORMS {
        for turn in 1..=2 {
            let file = std::fs::read_to_string(folder.path().join(format!("{name}-{turn}.sse"))).unwrap();
            for left in ["secret", "812", "1798640773", "c2Vjcm", KEY] {
                assert!(!file.contains(left), "{left} is in {name}-{turn}: {file}");
            }
            let mut answer = Answer::default();
            for event in decode(format, model, None, file.as_bytes()) {
                answer.push(&event.unwrap());
            }
            let reason = if turn == 1 { FinishReason::ToolCalls } else { FinishReason::Stop };
            assert_eq!(answer.finish_reason(), Some(reason), "{name}-{turn}");
            let message = answer.into_message();
            if turn == 1 {
                let call = message.tool_calls().next().unwrap();
                assert_eq!(
                    (call.name.as_str(), call.arguments.as_str()),
                    ("Read", r#"{"file_path":"note.txt"}"#)
                );
            } else {
                assert_eq!(message.plain_text(), "Red, heron.");
            }
        }
    }
}

/// A model that goes on calling tools can't spend more than was agreed.
#[tokio::test]
async fn it_stops_when_an_answer_is_not_what_was_planned() {
    let [first, ..] = script();
    let gateway = FakeModel::start([first.clone(), first]).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let address = format!("{}/api/v1/ai", gateway.url());
    let why = recorder::record(&address, KEY, folder.path(), &|_| {}).await.unwrap_err();
    assert!(why.contains("another way than planned"), "{why}");
    assert_eq!(gateway.requests().len(), 2);
}

#[test]
fn what_cannot_be_judged_is_not_written() {
    let clean = |text: &str| Scrubber::default().clean(text.as_bytes(), KEY);
    assert!(clean("data: not json\n\n").is_err());
    assert!(clean("<html>wrk_1</html>\n").is_err());
    assert!(clean("event: Hello wrk_1\n\n").is_err());
    let in_a_text = json!({"choices": [{"delta": {"content": format!("your key is {KEY}")}}]});
    assert!(clean(&format!("data: {in_a_text}\n\n")).unwrap_err().contains("still in it"));
    // A field nobody has thought of is emptied, and a count stays.
    let new = clean("data: {\"plan_name\":\"Gold\",\"left\":12.5,\"input_tokens\":7}\n\n").unwrap();
    assert_eq!(new, "data: {\"plan_name\":\"removed\",\"left\":0,\"input_tokens\":7}\n\n");
}
