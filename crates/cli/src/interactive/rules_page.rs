//! What `/permissions` shows: the rules that count, and whose they are.

use blinkcode_config::{Behavior, Config};
use blinkcode_tui::RuleRow;

use super::hooks::whose;
use crate::{out, session::Listed};

pub fn rows(config: &Config, rules: Vec<Listed>) -> Vec<RuleRow> {
    let row = |listed: Listed| RuleRow {
        from: match &listed.origin {
            Some(origin) => whose(config, origin),
            None => "Your yes, in this session".to_owned(),
        },
        line: listed.origin.map_or(0, |origin| origin.line),
        does: match listed.behavior {
            Behavior::Deny => "refuses",
            Behavior::Ask => "asks",
            Behavior::Allow => "allows",
        },
        rule: out::short(&listed.rule),
        problem: listed.problem,
    };
    rules.into_iter().map(row).collect()
}
