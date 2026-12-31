//! The last rows of the window: what the model is, and below it the lines of the person's own command.

mod support;

use blinkcode_tui::Code;
use serde_json::json;
use support::*;

/// 2F4: each has rows of its own, in every window that is high enough for both, also on the first screen and over a page.
#[test]
fn the_persons_own_lines_and_ours_never_share_a_row() {
    for lines in 1..=3 {
        for height in 8..50 {
            for (width, place) in [(60, "start"), (60, "talk"), (60, "page"), (100, "talk"), (30, "talk")] {
                let mut person = if place == "start" { Person::new() } else { Person::with_agents(0) };
                person.size = (width, height);
                let own: Vec<String> = (1..=lines).map(|n| format!("own-{n}")).collect();
                person.app.set_status_line(&own.join("\n"));
                if place == "page" {
                    person.types("/status");
                    person.press(Code::Enter);
                }
                let screen = person.screen();
                let rows: Vec<&str> = screen.lines().map(str::trim).collect();
                if !screen.contains("own-") {
                    assert!(height < 16 + lines, "{width}x{height} {place}\n{screen}");
                    continue;
                }
                for line in &own {
                    assert!(
                        rows.contains(&line.as_str()),
                        "{line} has no row of its own, {width}x{height} {place}\n{screen}"
                    );
                }
                if place == "talk" {
                    let first = rows.iter().position(|row| *row == "own-1").unwrap_or_default();
                    assert!(rows[first - 1].contains("Ask first on"), "ours stands right above\n{screen}");
                }
            }
        }
    }
}

/// 2K15: at 80 columns there is room for what the model is, how long it thinks, what it may do and how full it is.
#[test]
fn at_80_columns_the_last_row_says_how_long_it_thinks() {
    let mut missing = Vec::new();
    for mode in ["default", "accept-edits", "plan", "auto", "bypass"] {
        for effort in ["off", "minimal", "medium", "xhigh"] {
            let mut person = Person::with_agents(0);
            person.size = (80, 24);
            for event in [
                json!({"type": "model_changed", "model": "deepseek/deepseek-v4.1-flash"}),
                json!({"type": "effort_changed", "effort": effort}),
                json!({"type": "permission_mode_changed", "mode": mode}),
            ] {
                person.sees(None, event);
            }
            // The words about a mode are gone by then.
            person.waits(20_000);
            let screen = person.screen();
            let row = screen.lines().rfind(|row| !row.trim().is_empty()).unwrap_or_default().trim_end();
            let words = if effort == "off" { "thinking off" } else { effort };
            let has_all =
                [words, "deepseek-v4.1-flash", " on", "% context"].iter().all(|part| row.contains(part));
            if !has_all {
                missing.push(row.to_owned());
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
