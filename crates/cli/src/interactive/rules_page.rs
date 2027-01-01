//! What `/permissions` shows and changes: the rules that count, and whose they are.

use blinkcode_config::{Behavior, Config, Level};
use blinkcode_permissions::NotTaken;
use blinkcode_tui::{RuleDoes, RuleOrder, RulePlace, RuleRow, RuleTrouble};

use super::hooks::whose;
use crate::session::{Ledger, Listed};

pub fn rows(config: &Config, rules: &Ledger) -> Vec<RuleRow> {
    rules.list().into_iter().map(|listed| row(config, listed)).collect()
}

fn row(config: &Config, listed: Listed) -> RuleRow {
    RuleRow {
        from: match &listed.origin {
            Some(origin) => whose(config, origin),
            None => "Your yes, in this session".to_owned(),
        },
        file: file_of(&listed),
        line: listed.origin.map_or(0, |origin| origin.line),
        does: match listed.behavior {
            Behavior::Deny => RuleDoes::Refuses,
            Behavior::Ask => RuleDoes::Asks,
            Behavior::Allow => RuleDoes::Allows,
        },
        rule: listed.rule,
        problem: listed.problem,
        can_go: listed.can_go,
    }
}

fn file_of(listed: &Listed) -> Option<String> {
    listed.origin.as_ref().map(|origin| origin.file.display().to_string())
}

pub fn change(rules: &Ledger, order: &RuleOrder) -> Result<(), RuleTrouble> {
    match order {
        RuleOrder::Add { does, rule, place } => {
            let level = match place {
                RulePlace::Mine => Level::ProjectLocal,
                RulePlace::Project => Level::Project,
                RulePlace::Everywhere => Level::User,
            };
            rules.add(behavior(*does), rule, level).map_err(|why| match why {
                NotTaken::Wrong(words) => RuleTrouble::Said(words),
                NotTaken::TooWide => RuleTrouble::TooWide,
            })
        }
        RuleOrder::TakeAway(row) => rules.take_away(&listed(rules, row)?).map_err(RuleTrouble::Said),
        RuleOrder::PutBack(row) => {
            rules.put_back(behavior(row.does), &row.rule, row.file.as_deref()).map_err(RuleTrouble::Said)
        }
    }
}

fn behavior(does: RuleDoes) -> Behavior {
    match does {
        RuleDoes::Refuses => Behavior::Deny,
        RuleDoes::Asks => Behavior::Ask,
        RuleDoes::Allows => Behavior::Allow,
    }
}

/// The one that somebody saw, as it stands now.
fn listed(rules: &Ledger, row: &RuleRow) -> Result<Listed, RuleTrouble> {
    let is_it = |listed: &Listed| {
        listed.rule == row.rule && listed.behavior == behavior(row.does) && file_of(listed) == row.file
    };
    let gone = || RuleTrouble::Said(format!("{} isn't there any more", row.rule));
    rules.list().into_iter().find(is_it).ok_or_else(gone)
}
