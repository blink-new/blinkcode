//! What a person sends that no model can read at once.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::{Key, Reply, look::is_idle};
use support::{person::*, *};

/// Five megabytes are pasted. The model gets the beginning, the end and the name of a file with all of it, for
/// less than a tenth of its window, and the person hears how much was kept back.
#[tokio::test(flavor = "multi_thread")]
async fn a_huge_paste_costs_little_and_the_person_hears_of_it() {
    let stage = Stage::new([Reply::text("The disk is full.")]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("What broke? ").unwrap();
    let log: String =
        (0..95_000).map(|n| format!("{n:06} the server wrote a line of its log, all is well\n")).collect();
    assert!(log.len() > 5_000_000);
    terminal.paste(&log).unwrap();
    terminal.wait_for("lines").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("The disk is full.").unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("larger than") && screen.contains("5.") && screen.contains("MB"), "{screen}");
    assert_eq!(leave(terminal), 0);

    let request = stage.asked()[0].clone();
    let tokens = blinkcode_models::estimate_tokens(&request.to_string());
    assert!(tokens < 20_000, "{tokens} tokens");
    let sent = request["messages"].as_array().unwrap().iter().map(text_of).collect::<String>();
    assert!(
        sent.contains("What broke?")
            && sent.contains("000001 the server")
            && sent.contains("094999 the server")
    );
    let place = sent.split("The whole text is in ").nth(1).unwrap().split_whitespace().next().unwrap();
    let kept = std::fs::read_to_string(place.trim_end_matches('.')).unwrap();
    assert!(kept.contains(&log), "the file has all of it");
}
