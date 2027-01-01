//! What each wire format turns into, for good answers, odd ones and broken ones.

mod support;

use std::path::Path;

use blinkcode_api::ModelError;
use blinkcode_models::{Format, Prices, Rates, decode, decode_pieces};
use blinkcode_protocol::{Cost, FinishReason, Message, ModelEvent, PaidInCredits, Part, Usage};
use proptest::prelude::*;
use serde_json::{Value, json};
use support::{Answer, recorder};

type Items = Vec<Result<ModelEvent, ModelError>>;

const DEEPSEEK: &[u8] = include_bytes!("recorded/deepseek-v4.1-flash-1214.sse");
const GLM: &[u8] = include_bytes!("recorded/glm-5.4.sse");
const KIMI: &[u8] = include_bytes!("recorded/kimi-k3.2-flash.sse");
const LIVE_FIXTURES: &[&[u8]] = &[
    include_bytes!("recorded/live-check/deepseek-v4.1-flash-1214.jsonl"),
    include_bytes!("recorded/live-check/kimi-k3.2-flash.jsonl"),
    include_bytes!("recorded/live-check/glm-5.4.jsonl"),
    include_bytes!("recorded/live-check/claude-haiku-5.5.jsonl"),
    include_bytes!("recorded/live-check/gpt-6-luna.jsonl"),
];

fn stream(events: &[Value]) -> Vec<u8> {
    let mut text: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
    text.push_str("data: [DONE]\n\n");
    text.into_bytes()
}

fn chat(events: &[Value]) -> Items {
    decode(Format::Chat, "zai/glm-5.4", None, &stream(events))
}

fn delta(delta: Value) -> Value {
    json!({"id": "x", "model": "m", "choices": [{"index": 0, "delta": delta, "finish_reason": null}]})
}

fn kind(event: &Value) -> &str {
    event["type"].as_str().unwrap_or_default()
}

fn finish(reason: &str) -> Value {
    json!({"id": "x", "choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
}

fn piece(index: Value, id: Value, name: Value, arguments: Value) -> Value {
    delta(
        json!({"tool_calls": [{"index": index, "id": id, "function": {"name": name, "arguments": arguments}}]}),
    )
}

fn answer(items: &Items) -> Answer {
    let mut answer = Answer::default();
    items.iter().flatten().for_each(|event| answer.push(event));
    answer
}

fn error(items: &Items) -> ModelError {
    let errors: Vec<_> = items.iter().filter_map(|item| item.as_ref().err()).collect();
    assert_eq!(errors.len(), 1, "{items:?}");
    assert!(matches!(items.last(), Some(Err(_))), "nothing may follow the error: {items:?}");
    assert!(!items.iter().flatten().any(|event| matches!(event, ModelEvent::Finish { .. })), "{items:?}");
    errors[0].clone()
}

fn message(items: &Items) -> Message {
    if let Some(Err(error)) = items.last() {
        panic!("{error}");
    }
    answer(items).into_message()
}

fn calls(items: &Items) -> Vec<(String, String, String)> {
    message(items).tool_calls().map(|c| (c.id.clone(), c.name.clone(), c.arguments.clone())).collect()
}

fn text(items: &Items) -> String {
    message(items).plain_text()
}

/// Every promise the stream makes, whatever came in.
fn check_order(items: &Items) {
    let count =
        |wanted: fn(&ModelEvent) -> bool| items.iter().flatten().filter(|event| wanted(event)).count();
    assert!(count(|e| matches!(e, ModelEvent::Start { .. })) <= 1, "{items:?}");
    assert!(count(|e| matches!(e, ModelEvent::Usage { .. })) <= 1, "{items:?}");
    let ends =
        count(|e| matches!(e, ModelEvent::Finish { .. })) + items.iter().filter(|i| i.is_err()).count();
    assert_eq!(ends, 1, "{items:?}");
    assert!(matches!(items.last(), Some(Err(_) | Ok(ModelEvent::Finish { .. }))), "{items:?}");
    let mut open = Vec::new();
    for event in items.iter().flatten() {
        match event {
            ModelEvent::ToolCallStart { index, .. } => {
                assert_eq!(*index, open.len());
                open.push(true);
            }
            ModelEvent::ToolCallDelta { index, .. } => assert!(open[*index], "{items:?}"),
            ModelEvent::ToolCallEnd { index } => assert!(std::mem::replace(&mut open[*index], false)),
            _ => {}
        }
    }
}

#[test]
fn recorded_answers_of_three_models_are_read_whole() {
    for (model, bytes, thought, arguments, usage, reasoning) in [
        (
            "deepseek/deepseek-v4.1-flash-1214",
            DEEPSEEK,
            "The user says",
            "{\"path\": \"README.md\"}",
            (301, 95),
            55,
        ),
        ("zai/glm-5.4", GLM, "The user asks to read", "{\"path\":\"README.md\"}", (167, 31), 18),
        (
            "moonshotai/kimi-k3.2-flash",
            KIMI,
            "The user wants me",
            "{\"path\": \"README.md\"}",
            (178, 117),
            74,
        ),
    ] {
        let items = decode(Format::Chat, model, None, bytes);
        check_order(&items);
        assert_eq!(
            items[0],
            Ok(ModelEvent::Start { model: Some(model.into()), id: Some("chatcmpl-recorded".into()) })
        );
        let answer = answer(&items);
        assert_eq!(answer.finish_reason(), Some(FinishReason::ToolCalls));
        let expected = Usage { input: usage.0, output: usage.1, reasoning, ..Usage::default() };
        assert_eq!(answer.usage(), Some(expected));
        let cost = answer.cost().unwrap();
        assert!(cost.reported && (cost.usd - 0.025).abs() < 1e-12);
        assert_eq!(cost.paid, Some(PaidInCredits { credits: 0.1, whole: true }));
        // The service explains its prices with every call, and no conversation needs that.
        assert!(!items.iter().flatten().any(|event| matches!(event, ModelEvent::Notice { .. })));

        let message = message(&items);
        assert_eq!(message.parts.len(), 2);
        let Part::Reasoning { text, opaque: Some(opaque) } = &message.parts[0] else { panic!("{message:?}") };
        assert!(text.starts_with(thought), "{text}");
        assert_eq!((&opaque["model"], &opaque["field"]), (&json!(model), &json!("reasoning")));
        assert_eq!(opaque["details"], json!([{"type": "reasoning.text", "format": "unknown", "index": 0}]));
        let call = message.tool_calls().next().unwrap();
        assert_eq!((call.name.as_str(), call.arguments.as_str()), ("read_file", arguments));
    }
}

/// MODEL-052: live-check fixtures contain normalized events without provider ids or credentials.
#[test]
fn live_check_fixtures_are_sanitized() {
    for fixture in LIVE_FIXTURES {
        let text = std::str::from_utf8(fixture).unwrap();
        assert!(!text.is_empty());
        for line in text.lines() {
            let value: Value = serde_json::from_str(line).unwrap();
            assert!(value.get("id").is_none(), "{value}");
            assert!(!line.contains("blnk_") && !line.contains("api_key") && !line.contains("sk-"), "{line}");
        }
    }
}

/// MODEL-013, MODEL-014, MODEL-091
#[test]
fn nulls_and_strangers_are_ignored() {
    let items = chat(&[
        json!({"x": 1}),
        json!({"id": "x", "usage": null, "error": null}),
        json!({"choices": null}),
        json!({"choices": [{"index": 0, "delta": null}]}),
        json!({"choices": [null]}),
        delta(json!({"content": "a", "tool_calls": []})),
        delta(json!({"content": null, "tool_calls": null, "reasoning_details": null})),
        delta(json!({"content": "b"})),
        finish("stop"),
    ]);
    assert_eq!(text(&items), "ab");
    let named = b"event: ping\ndata: hello\n\nevent: vendor.trace\ndata: {\"x\":1}\n\ndata: 5\n\n";
    let whole = [named.as_slice(), &stream(&[delta(json!({"content": "a"})), finish("stop")])].concat();
    assert_eq!(text(&decode(Format::Chat, "m", None, &whole)), "a");
}

/// MODEL-015, MODEL-021, MODEL-022, MODEL-023
#[test]
fn an_answer_without_an_end_is_never_a_finished_one() {
    let body = |events: &[Value], tail: &str| {
        let mut text: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
        text.push_str(tail);
        decode(Format::Chat, "m", None, text.as_bytes())
    };
    let start = delta(json!({"content": "Let me"}));
    for (events, tail) in [
        (vec![start.clone()], ""),
        (vec![start.clone()], "data: [DONE]\n\n"),
        (vec![start.clone()], "data: {\"choices\":[{\"delta\":{},\"finish_rea"),
        (vec![delta(json!({"reasoning": "hm ".repeat(5_000)}))], ""),
        (vec![piece(json!(0), json!("a"), json!("Bash"), json!("{\"command\":\"rm -rf build/ca"))], ""),
        (vec![], ""),
    ] {
        let items = body(&events, tail);
        check_order(&items);
        let error = error(&items);
        assert!(matches!(error, ModelError::Unavailable { .. }), "{error:?}");
        assert!(error.to_string().contains("stopped before finishing the answer"), "{error}");
        assert_eq!(answer(&items).into_message().tool_calls().count(), 0);
    }
    let last = format!("data: {}", finish("stop"));
    assert_eq!(text(&body(&[start], &last)), "Let me");
}

/// MODEL-015, MODEL-024: the model's reason to stop completes an answer. A missing mark, or
/// trouble behind the reason, takes nothing away from it.
#[test]
fn a_finished_answer_needs_no_mark_at_the_end() {
    let usage = json!({"choices": [], "usage": {"prompt_tokens": 1, "completion_tokens": 1}});
    let call = piece(json!(0), json!("a"), json!("Read"), json!("{\"path\":\"x\"}"));
    for behind in ["", "data: {\"choi", "data: {\"error\":{\"message\":\"gone\"}}\n\n"] {
        let events = [call.clone(), finish("tool_calls"), usage.clone()];
        let mut body: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
        body.push_str(behind);
        let items = decode(Format::Chat, "m", None, body.as_bytes());
        check_order(&items);
        assert_eq!(calls(&items).len(), 1, "{behind}");
        assert_eq!(answer(&items).usage().unwrap().output, 1);
    }
    let mut claude_events = claude_answer();
    assert_eq!(claude_events.pop().unwrap()["type"], "message_stop");
    assert_eq!(calls(&claude(&claude_events)).len(), 2);
}

/// MODEL-025, MODEL-026, MODEL-027, MODEL-185, MODEL-268
#[test]
fn usage_and_price_count_once_and_the_last_one_wins() {
    let usage = |output: u64, cost: Value| json!({"choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": output, "cost": cost, "credits": 0.53}});
    let mut events: Vec<Value> = (1..500).map(|n| usage(n, Value::Null)).collect();
    events.insert(0, delta(json!({"content": "a"})));
    events.extend([finish("stop"), usage(500, json!(0.01)), finish("stop"), usage(500, json!(0.01))]);
    let mut bytes = stream(&events);
    bytes.extend(stream(&[delta(json!({"content": "x"}))]));
    let items = decode(Format::Chat, "m", None, &bytes);
    check_order(&items);
    let answer = answer(&items);
    assert_eq!(answer.usage().unwrap().output, 500);
    assert_eq!(answer.cost().unwrap().usd, 0.01);
    assert_eq!(answer.into_message().plain_text(), "a");
}

/// MODEL-183
#[test]
fn without_a_reported_price_the_list_is_used_and_said_so() {
    let base = Rates { input: 1.0, output: 2.0, ..Rates::default() };
    let events = [
        delta(json!({"content": "a"})),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
               "usage": {"prompt_tokens": 1_000_000, "completion_tokens": 500_000}}),
    ];
    let prices = Some(Prices { base, tiers: vec![] });
    let cost = answer(&decode(Format::Chat, "m", prices, &stream(&events))).cost().unwrap();
    assert!((cost.usd - 2.0).abs() < 1e-9 && !cost.reported);
    assert_eq!(answer(&chat(&events)).cost(), None, "an unknown price is not zero");
}

/// The real answers of the Vercel AI Gateway in all three forms, each with a made-up price in the places where
/// the real one stood.
#[test]
fn the_price_of_a_gateway_counts_in_every_form() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recorded/forms");
    let base = Rates { input: 1.0, output: 2.0, ..Rates::default() };
    let prices = || Some(Prices { base, tiers: vec![] });
    for (name, format, _) in recorder::FORMS {
        for turn in 1..=2 {
            let real = std::fs::read_to_string(folder.join(format!("{name}-{turn}.sse"))).unwrap();
            let cost_with = |cost: &str, market: &str, has_own_key: bool| {
                let lines = real.lines().map(|line| {
                    let Some(mut event) = line
                        .strip_prefix("data: {")
                        .map(|rest| serde_json::from_str::<Value>(&format!("{{{rest}")).unwrap())
                    else {
                        return format!("{line}\n");
                    };
                    let number = |text: &str| text.parse::<f64>().map_or(json!(text), |usd| json!(usd));
                    if event["usage"].get("cost").is_some() {
                        event["usage"]["cost"] = number(cost);
                        event["usage"]["market_cost"] = number(market);
                        event["usage"]["is_byok"] = json!(has_own_key);
                    }
                    for place in ["/provider_metadata/gateway", "/response/provider_metadata/gateway"] {
                        if let Some(gateway) = event.pointer_mut(place) {
                            gateway["cost"] = json!(cost);
                            gateway["marketCost"] = json!(market);
                        }
                    }
                    format!("data: {event}\n")
                });
                let copy: String = lines.collect();
                answer(&decode(format, "m", prices(), copy.as_bytes())).cost().unwrap()
            };
            assert_eq!(cost_with("0.25", "0.2", false), Cost::reported(0.25), "{name}-{turn}");
            assert_eq!(cost_with("0", "0.5", true), Cost::estimated(0.5), "{name}-{turn}");
            for odd in ["?", "-1"] {
                let listed = cost_with(odd, "0.5", false);
                assert!(
                    !listed.reported && listed.usd > 0.0 && listed.usd < 0.01,
                    "{name}-{turn}: {listed:?}"
                );
            }
        }
    }
}

/// MODEL-028, MODEL-029, MODEL-030, MODEL-031
#[test]
fn the_reason_to_stop_is_understood() {
    let call = || piece(json!(0), json!("c"), json!("Read"), json!("{}"));
    let reason = |events: &[Value]| answer(&chat(events)).finish_reason();
    assert_eq!(reason(&[call(), finish("stop")]), Some(FinishReason::ToolCalls));
    assert_eq!(reason(&[finish("tool_calls")]), Some(FinishReason::Stop));
    assert_eq!(reason(&[finish("eos")]), Some(FinishReason::Stop));
    assert_eq!(reason(&[finish("sensitive")]), Some(FinishReason::ContentFilter));
    assert_eq!(reason(&[finish(""), finish("length")]), Some(FinishReason::Length));
    for word in ["network_error", "insufficient_system_resource", "aborted", "something_new"] {
        let error = error(&chat(&[delta(json!({"content": "a"})), finish(word)]));
        assert!(error.may_retry() && error.to_string().contains(word), "{error}");
    }
    let full = error(&chat(&[finish("model_context_window_exceeded")]));
    assert!(matches!(full, ModelError::ContextTooLong { .. }));

    let last = json!({"choices": [{"index": 0, "finish_reason": "tool_calls",
        "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "\"}"}}]}}]});
    let items = chat(&[piece(json!(0), json!("c"), json!("Read"), json!("{\"a\":\"")), last]);
    assert_eq!(calls(&items)[0].2, "{\"a\":\"\"}");
}

/// MODEL-032
#[test]
fn only_the_first_of_several_choices_counts() {
    let both = json!({"choices": [
        {"index": 1, "delta": {"content": "no"}}, {"index": 0, "delta": {"content": "yes"}}]});
    let other = json!({"choices": [{"index": 1, "delta": {"content": "no"}, "finish_reason": "stop"}]});
    assert_eq!(text(&chat(&[both, other, finish("stop")])), "yes");
}

/// MODEL-043, MODEL-044, MODEL-045, MODEL-047
#[test]
fn an_error_inside_an_answer_is_told_once() {
    let twice = [
        delta(json!({"content": "Let me"})),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "error"}],
               "error": {"message": "It broke", "code": "stream_interrupted"}}),
        json!({"error": {"message": "It broke", "code": "stream_interrupted"}}),
    ];
    let items = chat(&twice);
    check_order(&items);
    assert!(error(&items).may_retry());
    assert_eq!(answer(&items).into_message().plain_text(), "Let me");

    let full = error(&chat(&[json!({"error": {"message": "The request queue is full", "code": 503}})]));
    assert!(full.may_retry() && full.to_string().contains("queue is full"));
    let hidden =
        json!({"base_resp": {"status_code": 1008, "status_msg": "insufficient balance"}, "choices": null});
    assert!(error(&chat(&[hidden])).to_string().contains("insufficient balance"));
    let named = b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
    assert!(error(&decode(Format::Messages, "claude", None, named)).may_retry());
    assert!(
        error(&decode(Format::Chat, "m", None, b"event: error\ndata: gone\n\n")).to_string().contains("gone")
    );
}

/// MODEL-261: what a broken answer cost is still told.
#[test]
fn a_broken_answer_still_has_its_price() {
    let events = [
        delta(json!({"content": "a"})),
        json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": 7, "cost": 0.5}}),
        json!({"error": "gone"}),
    ];
    let items = chat(&events);
    error(&items);
    assert_eq!(answer(&items).cost().unwrap().usd, 0.5);
}

/// MODEL-079, MODEL-080, MODEL-081, MODEL-082, MODEL-088
#[test]
fn calls_are_put_together_however_they_are_numbered() {
    let none = || Value::Null;
    let args = |index: Value, text: &str| piece(index, none(), none(), json!(text));
    let begin = |index: Value, id: &str| piece(index, json!(id), json!("Read"), none());
    let two = |events: &[Value]| {
        let mut events = events.to_vec();
        events.push(finish("tool_calls"));
        let items = chat(&events);
        check_order(&items);
        calls(&items).into_iter().map(|(id, _, arguments)| format!("{id}{arguments}")).collect::<Vec<_>>()
    };
    let expected = ["a{\"p\":1}", "b{\"p\":2}"];
    // Side by side, in turns.
    assert_eq!(
        two(&[
            begin(json!(0), "a"),
            begin(json!(1), "b"),
            args(json!(1), "{\"p\":"),
            args(json!(0), "{\"p\":"),
            args(json!(1), "2}"),
            args(json!(0), "1}"),
        ]),
        expected
    );
    // Numbers with gaps, huge ones, and ones written as text.
    for (first, second) in [(json!(1), json!(3)), (json!("0"), json!("1")), (json!(0), json!(4294967295_u32))]
    {
        assert_eq!(
            two(&[
                begin(first.clone(), "a"),
                begin(second.clone(), "b"),
                args(second, "{\"p\":2}"),
                args(first, "{\"p\":1}")
            ]),
            expected
        );
    }
    // The same number for two calls, no number at all, and a senseless one.
    for index in [json!(0), none(), json!(-1)] {
        assert_eq!(
            two(&[
                begin(index.clone(), "a"),
                args(index.clone(), "{\"p\":1}"),
                begin(index.clone(), "b"),
                args(index, "{\"p\":2}"),
            ]),
            expected
        );
    }
    // Id and name in every piece.
    let full = |text: &str| piece(json!(0), json!("a"), json!("Read"), json!(text));
    let items = chat(&[full("{\"p\""), full(":1}"), finish("tool_calls")]);
    assert_eq!(calls(&items), [("a".to_owned(), "Read".to_owned(), "{\"p\":1}".to_owned())]);
}

/// MODEL-083, MODEL-084, MODEL-090, MODEL-089
#[test]
fn every_call_gets_an_id_of_its_own_and_a_name_or_none() {
    let read = |index: u64, id: Value| piece(json!(index), id, json!("Read"), json!("{}"));
    let items = chat(&[
        read(0, json!("")),
        read(1, Value::Null),
        read(2, json!("x")),
        read(3, json!("x")),
        finish("stop"),
    ]);
    let mut ids: Vec<String> = calls(&items).into_iter().map(|(id, ..)| id).collect();
    assert_eq!((ids[2].as_str(), ids[3].as_str()), ("x", "x_2"));
    ids.sort();
    ids.dedup();
    assert!(ids.len() == 4 && ids.iter().all(|id| !id.is_empty()));

    let nameless = chat(&[piece(json!(0), json!("a"), json!(""), json!("{\"p\":1}")), finish("stop")]);
    assert_eq!(calls(&nameless), [("a".to_owned(), String::new(), "{\"p\":1}".to_owned())]);
    // A name in pieces: the first piece counts, and the engine answers that there is no such tool.
    let cut = chat(&[
        piece(json!(0), json!("a"), json!("read_"), Value::Null),
        piece(json!(0), Value::Null, json!("file"), json!("{}")),
        finish("stop"),
    ]);
    assert_eq!(calls(&cut)[0].1, "read_");
}

/// MODEL-092, MODEL-095, MODEL-002, MODEL-003
#[test]
fn arguments_arrive_exactly() {
    let one = |pieces: &[Value]| {
        let mut events = vec![piece(json!(0), json!("a"), json!("Write"), Value::Null)];
        events.extend(pieces.iter().map(|text| piece(json!(0), Value::Null, Value::Null, text.clone())));
        events.push(finish("tool_calls"));
        calls(&chat(&events)).remove(0).2
    };
    assert_eq!(one(&[json!({"path": "a.txt"})]), "{\"path\":\"a.txt\"}");
    assert_eq!(one(&[json!("{\"path\":"), json!("\"a\"}"), json!("{\"path\":\"a\"}")]), "{\"path\":\"a\"}");
    assert_eq!(one(&[json!("{\"t\":\"送金\\n🧑‍💻"), json!("\"}")]), "{\"t\":\"送金\\n🧑‍💻\"}");
    let halves = one(&[json!("{\"t\":\"\\ud83d"), json!("\\ude00\"}")]);
    assert_eq!(serde_json::from_str::<Value>(&halves).unwrap(), json!({"t": "😀"}));
}

/// MODEL-095: an object can hold one that begins with the same letters.
#[test]
fn a_piece_that_begins_like_the_rest_is_no_repetition() {
    let sent = |pieces: &[&str]| {
        let mut events = vec![piece(json!(0), json!("a"), json!("Find"), Value::Null)];
        events.extend(pieces.iter().map(|text| piece(json!(0), Value::Null, Value::Null, json!(text))));
        events.push(finish("tool_calls"));
        calls(&chat(&events)).remove(0).2
    };
    assert_eq!(sent(&["{\"filter\":", "{\"filter\":1}}"]), "{\"filter\":{\"filter\":1}}");
    assert_eq!(sent(&["{", "{\"a\":1}"]), "{{\"a\":1}", "broken is told as broken, not repaired on a guess");
    assert_eq!(sent(&["{\"a\":[1,", "1,", "1]}"]), "{\"a\":[1,1,1]}");
}

/// MODEL-102, MODEL-103, MODEL-153
#[test]
fn a_limit_cuts_the_last_call_and_spares_the_ones_before() {
    let call = |index: u64, id: &str, text: &str| piece(json!(index), json!(id), json!("Bash"), json!(text));
    let kept = |events: &[Value]| {
        let items = chat(events);
        check_order(&items);
        assert_eq!(answer(&items).finish_reason(), Some(FinishReason::Length));
        calls(&items).into_iter().map(|(id, ..)| id).collect::<Vec<_>>()
    };
    let whole = "{\"command\":\"ls\"}";
    assert_eq!(kept(&[call(0, "a", whole), call(1, "b", "{\"comm"), finish("length")]), ["a"]);
    assert!(kept(&[call(0, "a", "{\"command\":\"rm -rf ./build\"}"), finish("length")]).is_empty());
    assert_eq!(kept(&[call(0, "a", "{\"x"), call(1, "b", whole), call(2, "c", ""), finish("length")]), ["b"]);
}

/// MODEL-140, MODEL-145
#[test]
fn reasoning_is_shown_once_under_any_name() {
    let thought = |events: &[Value]| {
        let message = message(&chat(events));
        let Part::Reasoning { text, opaque: Some(opaque) } = &message.parts[0] else { panic!("{message:?}") };
        (
            text.clone(),
            opaque.get("field").and_then(Value::as_str).unwrap_or("-").to_owned(),
            message.plain_text(),
        )
    };
    for field in ["reasoning", "reasoning_content", "reasoning_text"] {
        let events = [delta(json!({field: "hm"})), delta(json!({"content": "so"})), finish("stop")];
        assert_eq!(thought(&events), ("hm".into(), field.into(), "so".into()));
    }
    let both = json!({"reasoning": "hm", "reasoning_content": "hm",
        "reasoning_details": [{"type": "reasoning.text", "text": "hm"}], "content": "so"});
    assert_eq!(thought(&[delta(both), finish("stop")]).0, "hm");
    let details = |detail: Value| delta(json!({"reasoning_details": [detail]}));
    let events = [
        details(json!({"type": "reasoning.summary", "summary": "a", "index": 0})),
        details(json!({"type": "reasoning.summary", "summary": "b", "index": 0})),
        details(json!({"type": "reasoning.encrypted", "data": "ZZ", "index": 1})),
        delta(json!({"content": "so"})),
        finish("stop"),
    ];
    let message = message(&chat(&events));
    let Part::Reasoning { text, opaque: Some(opaque) } = &message.parts[0] else { panic!() };
    assert_eq!(text, "ab");
    assert_eq!(
        opaque["details"],
        json!([{"type": "reasoning.summary", "summary": "ab", "index": 0},
               {"type": "reasoning.encrypted", "data": "ZZ", "index": 1}])
    );
}

/// MODEL-149, MODEL-150
#[test]
fn thinking_inside_the_text_is_taken_out_only_at_the_start() {
    let read = |model: &str, pieces: &[&str]| {
        let mut events: Vec<Value> = pieces.iter().map(|text| delta(json!({"content": text}))).collect();
        events.push(finish("stop"));
        let message = message(&decode(Format::Chat, model, None, &stream(&events)));
        let thought = message.parts.iter().find_map(|part| match part {
            Part::Reasoning { text, .. } => Some(text.clone()),
            _ => None,
        });
        (thought, message.plain_text())
    };
    let planned = (Some("plan".to_owned()), "Answer".to_owned());
    assert_eq!(read("qwen3-32b", &["<think>plan</think>Answer"]), planned);
    assert_eq!(read("qwen3-32b", &["\n<thi", "nk>pl", "an</", "thi", "nk>Ans", "wer"]), planned);
    let quote = "The tag `<think>` opens and </think> closes.";
    assert_eq!(read("qwen3-32b", &[quote]), (None, quote.to_owned()));
    assert_eq!(read("qwen3-32b", &["<", "b>"]), (None, "<b>".to_owned()));
    assert_eq!(read("claude-opus-5", &["<think>a</think>b"]), (None, "<think>a</think>b".to_owned()));
    let own_field =
        [delta(json!({"reasoning": "hm"})), delta(json!({"content": "<think>x</think>"})), finish("stop")];
    assert_eq!(text(&decode(Format::Chat, "qwen3", None, &stream(&own_field))), "<think>x</think>");
}

/// MODEL-100, MODEL-097
#[test]
fn text_between_calls_keeps_its_place_and_500_calls_are_fine() {
    let call = |index: u64| piece(json!(index), json!(format!("c{index}")), json!("Read"), json!("{}"));
    let say = |text: &str| delta(json!({"content": text}));
    let mixed = message(&chat(&[say("Now"), call(0), say("and"), call(1), finish("tool_calls")]));
    let kinds: Vec<bool> = mixed.parts.iter().map(|part| matches!(part, Part::Text { .. })).collect();
    assert_eq!(kinds, [true, false, true, false]);
    let mut many: Vec<Value> = (0..500).map(call).collect();
    many.push(finish("tool_calls"));
    let ids: Vec<String> = calls(&chat(&many)).into_iter().map(|(id, ..)| id).collect();
    assert_eq!(ids, (0..500).map(|n| format!("c{n}")).collect::<Vec<_>>());
}

/// A piece of the answer that can't be read must not go missing without a word.
#[test]
fn a_broken_event_of_ours_is_an_error() {
    let broken = b"event: content_block_delta\ndata: x\"type\":\"content_block_delta\"}\n\n";
    assert!(error(&decode(Format::Messages, "claude", None, broken)).to_string().contains("can't be read"));
}

/// MODEL-020
#[test]
fn a_very_deep_event_is_an_error() {
    let deep = format!("data: {}\n\n", "[".repeat(100_000));
    assert!(matches!(
        error(&decode(Format::Chat, "m", None, deep.as_bytes())),
        ModelError::Unavailable { .. }
    ));
}

/// Google puts a signature beside a call, and refuses the next request without it.
#[test]
fn a_signature_of_a_call_is_kept() {
    let extra = json!({"google": {"thought_signature": "S"}});
    let call = json!({"tool_calls": [{"index": 0, "id": "a", "extra_content": extra,
        "function": {"name": "Read", "arguments": "{}"}}]});
    let message = message(&decode(Format::Chat, "gemini-4", None, &stream(&[delta(call), finish("stop")])));
    let Some(Part::Reasoning { opaque: Some(opaque), .. }) = message.parts.last() else {
        panic!("{message:?}")
    };
    assert_eq!((&opaque["call"], &opaque["extra_content"]), (&json!("a"), &extra));
}

fn claude(events: &[Value]) -> Items {
    let text: String = events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", kind(e))).collect();
    decode(Format::Messages, "claude-opus-5.6", None, text.as_bytes())
}

fn claude_answer() -> Vec<Value> {
    vec![
        json!({"type": "message_start", "message": {"id": "msg_1", "model": "claude-opus-5-6",
            "usage": {"input_tokens": 100, "cache_read_input_tokens": 900, "cache_creation_input_tokens": 50, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
        json!({"type": "ping"}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "a \n"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "Si"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "g"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "content_block_start", "index": 2, "content_block": {"type": "redacted_thinking", "data": "R"}}),
        json!({"type": "content_block_stop", "index": 2}),
        json!({"type": "content_block_start", "index": 3, "content_block": {"type": "tool_use", "id": "t1", "name": "Read", "input": {}}}),
        json!({"type": "content_block_start", "index": 4, "content_block": {"type": "tool_use", "id": "t2", "name": "Read", "input": {}}}),
        json!({"type": "content_block_delta", "index": 4, "delta": {"type": "input_json_delta", "partial_json": "{\"p\":"}}),
        json!({"type": "content_block_stop", "index": 3}),
        json!({"type": "content_block_delta", "index": 4, "delta": {"type": "input_json_delta", "partial_json": "2}"}}),
        json!({"type": "content_block_stop", "index": 4}),
        json!({"type": "message_delta", "delta": {"stop_reason": null}, "usage": {"output_tokens": 50}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 120, "cost": 0.02}}),
        json!({"type": "message_stop"}),
    ]
}

/// MODEL-142, MODEL-143, MODEL-145, MODEL-187, MODEL-327, MODEL-328, MODEL-329
#[test]
fn a_messages_answer_keeps_every_block_in_its_place() {
    let items = claude(&claude_answer());
    check_order(&items);
    let answer = answer(&items);
    assert_eq!((answer.id(), answer.model()), (Some("msg_1"), Some("claude-opus-5-6")));
    let usage = Usage { input: 1050, cache_read: 900, cache_write: 50, output: 120, reasoning: 0 };
    assert_eq!(answer.usage(), Some(usage));
    assert_eq!(answer.cost().unwrap().usd, 0.02);
    assert_eq!(answer.finish_reason(), Some(FinishReason::ToolCalls));
    let parts = answer.into_message().parts;
    let Part::Reasoning { text, opaque: Some(opaque) } = &parts[0] else { panic!("{parts:?}") };
    assert_eq!((text.as_str(), &opaque["signature"]), ("a \n", &json!("Sig")));
    assert_eq!(parts[1], Part::Text { text: String::new() });
    let Part::Reasoning { text, opaque: Some(opaque) } = &parts[2] else { panic!("{parts:?}") };
    assert_eq!((text.as_str(), &opaque["redacted"]), ("", &json!("R")));
    let Part::ToolCall(empty) = &parts[3] else { panic!("{parts:?}") };
    assert_eq!((empty.id.as_str(), empty.arguments.as_str()), ("t1", ""));
    let Part::ToolCall(call) = &parts[4] else { panic!("{parts:?}") };
    assert_eq!((call.id.as_str(), call.arguments.as_str()), ("t2", "{\"p\":2}"));
}

/// MODEL-030, MODEL-103, MODEL-159, MODEL-330, MODEL-331
#[test]
fn a_messages_answer_that_must_not_be_used_runs_nothing() {
    let end = |reason: &str| {
        let mut events = claude_answer();
        let at = events.len() - 2;
        events[at]["delta"]["stop_reason"] = json!(reason);
        claude(&events)
    };
    let refused = answer(&end("refusal"));
    assert_eq!(refused.finish_reason(), Some(FinishReason::ContentFilter));
    // The first call was closed and something came after it, so it is whole.
    let cut = end("max_tokens");
    assert_eq!(answer(&cut).finish_reason(), Some(FinishReason::Length));
    let kept: Vec<String> = calls(&cut).into_iter().map(|(id, ..)| id).collect();
    assert_eq!(kept, ["t1"], "the last one may be cut, though it looks whole");
    for reason in ["schema_enforcement_failed", "pause_turn"] {
        assert!(error(&end(reason)).may_retry());
    }
    assert!(matches!(error(&end("model_context_window_exceeded")), ModelError::ContextTooLong { .. }));
}

/// MODEL-144
#[test]
fn thinking_without_its_signature_is_not_sent_back() {
    let items = claude(&claude_answer()[..4]);
    error(&items);
    let parts = answer(&items).into_message().parts;
    assert_eq!(parts, [Part::Reasoning { text: "a \n".into(), opaque: None }]);
}

fn gpt(events: &[Value]) -> Items {
    let text: String = events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", kind(e))).collect();
    decode(Format::Responses, "gpt-6", None, text.as_bytes())
}

fn gpt_items() -> (Value, Value, Value) {
    (
        json!({"type": "reasoning", "id": "rs_1", "summary": [{"type": "summary_text", "text": "plan"}], "encrypted_content": "E"}),
        json!({"type": "message", "id": "msg_1", "role": "assistant", "phase": "commentary",
               "content": [{"type": "output_text", "text": "Now"}]}),
        json!({"type": "function_call", "id": "fc_1", "call_id": "c1", "name": "Read", "arguments": "{\"p\":1}"}),
    )
}

fn gpt_end(status: &str, output: Value) -> Value {
    json!({"type": format!("response.{status}"), "response": {"id": "resp_1", "model": "gpt-6-x", "status": status,
        "output": output, "usage": {"input_tokens": 100, "input_tokens_details": {"cached_tokens": 90},
        "output_tokens": 20, "output_tokens_details": {"reasoning_tokens": 15}, "cost": 0.03}}})
}

/// MODEL-148, MODEL-187, MODEL-334
#[test]
fn a_responses_answer_is_the_same_in_pieces_and_whole() {
    let (reasoning, text, call) = gpt_items();
    let begun = |item: &Value, name: &str, empty: Value| {
        let mut item = item.clone();
        item[name] = empty;
        item
    };
    let created = json!({"type": "response.created", "response": {"id": "resp_1", "model": "gpt-6-x"}});
    let added = |place: u64, item: Value| json!({"type": "response.output_item.added", "output_index": place, "item": item});
    let done = |place: u64, item: &Value| json!({"type": "response.output_item.done", "output_index": place, "item": item});
    let end = gpt_end("completed", json!([reasoning, text, call]));
    let pieces = [
        created.clone(),
        added(0, begun(&reasoning, "summary", json!([]))),
        json!({"type": "response.reasoning_summary_part.added", "output_index": 0}),
        json!({"type": "response.reasoning_summary_text.delta", "output_index": 0, "delta": "pl"}),
        json!({"type": "response.reasoning_summary_text.delta", "output_index": 0, "delta": "an"}),
        done(0, &reasoning),
        added(1, begun(&text, "content", json!([]))),
        json!({"type": "response.output_text.delta", "output_index": 1, "delta": "Now"}),
        done(1, &text),
        added(2, begun(&call, "arguments", json!(""))),
        json!({"type": "response.function_call_arguments.delta", "output_index": 2, "delta": "{\"p\""}),
        json!({"type": "response.function_call_arguments.delta", "output_index": 2, "delta": ":1}"}),
        done(2, &call),
        end.clone(),
    ];
    let only_items = [created.clone(), done(0, &reasoning), done(1, &text), done(2, &call), end.clone()];
    let without_places = only_items.iter().cloned().map(|mut event| {
        event.as_object_mut().unwrap().shift_remove("output_index");
        event
    });
    let expected = message(&gpt(&pieces));
    for events in [pieces.to_vec(), only_items.to_vec(), without_places.collect(), vec![created, end]] {
        let items = gpt(&events);
        check_order(&items);
        let answer = answer(&items);
        assert_eq!(answer.model(), Some("gpt-6-x"));
        let usage = Usage { input: 100, cache_read: 90, cache_write: 0, output: 20, reasoning: 15 };
        assert_eq!((answer.usage(), answer.finish_reason()), (Some(usage), Some(FinishReason::ToolCalls)));
        assert_eq!(answer.into_message(), expected);
    }
    let Part::Reasoning { text, opaque: Some(opaque) } = &expected.parts[0] else { panic!("{expected:?}") };
    assert_eq!(text, "plan");
    assert_eq!(
        opaque["item"],
        json!({"type": "reasoning", "summary": [{"type": "summary_text", "text": "plan"}], "encrypted_content": "E"})
    );
    let Part::Reasoning { opaque: Some(phase), .. } = &expected.parts[1] else { panic!("{expected:?}") };
    assert_eq!(phase["phase"], "commentary");
    assert_eq!(expected.tool_calls().next().unwrap().arguments, "{\"p\":1}");
}

/// MODEL-042, MODEL-335
#[test]
fn a_responses_answer_that_stops_early_says_why() {
    let stopped = |reason: &str| {
        let mut end = gpt_end("incomplete", json!([]));
        end["response"]["incomplete_details"] = json!({"reason": reason});
        answer(&gpt(&[end]))
    };
    let long = stopped("max_output_tokens");
    assert_eq!((long.finish_reason(), long.cost().unwrap().usd), (Some(FinishReason::Length), 0.03));
    assert_eq!(stopped("content_filter").finish_reason(), Some(FinishReason::ContentFilter));
    let failed = json!({"type": "response.failed", "response": {"status": "failed",
        "error": {"code": "server_error", "message": "It fell over"}}});
    let error = error(&gpt(&[failed]));
    assert!(error.may_retry() && error.to_string().starts_with("It fell over"), "{error}");
}

fn samples() -> Vec<(Format, &'static str, Vec<u8>)> {
    let named = |events: &[Value]| {
        let one = |e: &Value| format!("event: {}\r\ndata: {e}\r\n\r\n", kind(e));
        events.iter().map(one).collect::<String>().into_bytes()
    };
    let (reasoning, text, call) = gpt_items();
    let emoji = stream(&[
        delta(json!({"content": "<think>銀行送金"})),
        delta(json!({"content": " 🧑‍💻</think>é"})),
        piece(json!(0), json!("a"), json!("Write"), json!("{\"t\":\"送金\\n🧑‍💻\"}")),
        finish("tool_calls"),
    ]);
    vec![
        (Format::Chat, "deepseek/deepseek-v4.1-flash-1214", DEEPSEEK.to_vec()),
        (Format::Chat, "moonshotai/kimi-k3.2-flash", KIMI.to_vec()),
        (Format::Chat, "qwen3-32b", emoji),
        (Format::Messages, "claude-opus-5.6", named(&claude_answer())),
        (Format::Responses, "gpt-6", named(&[gpt_end("completed", json!([reasoning, text, call]))])),
    ]
}

/// MODEL-001, MODEL-002
#[test]
fn small_pieces_of_any_size_give_the_same_events() {
    for (format, model, bytes) in samples() {
        let whole = decode(format, model, None, &bytes);
        check_order(&whole);
        assert!(!format!("{whole:?}").contains('\u{FFFD}'));
        for size in [1, 2, 3, 5, 7, 64] {
            assert_eq!(decode_pieces(format, model, None, bytes.chunks(size)), whole, "{model} by {size}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_pieces_give_the_same_events(which in 0_usize..5, cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..20)) {
        let (format, model, bytes) = samples().swap_remove(which);
        let mut cuts: Vec<usize> = cuts.iter().map(|cut| cut.index(bytes.len())).collect();
        cuts.extend([0, bytes.len()]);
        cuts.sort_unstable();
        let pieces = cuts.windows(2).map(|w| &bytes[w[0]..w[1]]);
        prop_assert_eq!(decode_pieces(format, model, None, pieces), decode(format, model, None, &bytes));
    }

    /// An answer that is cut anywhere is an error, or it was cut behind its real end.
    #[test]
    fn a_cut_answer_never_looks_finished(which in 0_usize..5, cut in any::<prop::sample::Index>()) {
        let (format, model, bytes) = samples().swap_remove(which);
        let whole = decode(format, model, None, &bytes);
        let part = decode(format, model, None, &bytes[..cut.index(bytes.len())]);
        check_order(&part);
        if part.last().unwrap().is_ok() {
            prop_assert_eq!(answer(&part).into_message(), answer(&whole).into_message());
        } else {
            let whole = answer(&whole).into_message();
            for call in answer(&part).into_message().tool_calls() {
                prop_assert!(whole.tool_calls().any(|other| other == call), "half a call looks whole: {:?}", call);
            }
        }
    }

    #[test]
    fn garbage_ends_in_order_and_without_a_panic(
        which in 0_usize..5,
        spots in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..30),
    ) {
        let (format, model, mut bytes) = samples().swap_remove(which);
        for (at, byte) in spots {
            let at = at.index(bytes.len());
            bytes[at] = byte;
        }
        check_order(&decode(format, model, None, &bytes));
    }

    #[test]
    fn any_json_in_any_format_ends_in_order(values in prop::collection::vec(any_event(), 0..12)) {
        for format in [Format::Chat, Format::Messages, Format::Responses] {
            check_order(&decode(format, "qwen3", None, &stream(&values)));
        }
    }
}

/// Events made of the right words in the wrong places.
fn any_event() -> impl Strategy<Value = Value> {
    let word = prop::sample::select(vec![
        "stop",
        "tool_calls",
        "length",
        "",
        "function",
        "function_call",
        "message",
        "reasoning",
        "text",
        "thinking",
        "tool_use",
        "message_start",
        "content_block_start",
        "content_block_delta",
        "content_block_stop",
        "message_delta",
        "message_stop",
        "input_json_delta",
        "response.output_item.done",
        "response.output_item.added",
        "response.completed",
        "response.function_call_arguments.delta",
        "{\"a\":1}",
        "<think>",
        "</think>",
        "😀",
    ]);
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        word.prop_map(Value::from),
    ];
    let key = prop::sample::select(vec![
        "choices",
        "delta",
        "message",
        "content",
        "tool_calls",
        "index",
        "id",
        "function",
        "name",
        "arguments",
        "finish_reason",
        "usage",
        "prompt_tokens",
        "completion_tokens",
        "cost",
        "type",
        "content_block",
        "text",
        "thinking",
        "signature",
        "partial_json",
        "stop_reason",
        "response",
        "output",
        "item",
        "output_index",
        "call_id",
        "reasoning",
        "reasoning_details",
        "details",
        "data",
        "input",
        "status",
    ]);
    leaf.prop_recursive(5, 40, 6, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..3).prop_map(Value::from),
            prop::collection::vec((key.clone(), inner), 0..6)
                .prop_map(|pairs| Value::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())),
        ]
    })
}
