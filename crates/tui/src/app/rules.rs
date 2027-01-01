//! The keys on the page of `/permissions`.

use super::*;
use crate::{
    page::Sheet,
    rules_page::{self, Adding, RuleDoes, RuleOrder, RuleRow, RuleTrouble, RulesPage, Step},
};

const TITLE: &str = "Permissions";

impl App {
    pub fn show_rules(&mut self, rows: Vec<RuleRow>) {
        self.open_page(Page::new(TITLE, About::Rules(Box::new(RulesPage { rows, ..RulesPage::default() }))));
    }

    pub(super) fn rules_sheet(&self, rules: &RulesPage, marked: usize, width: usize) -> Sheet {
        let has_none = matches!(self.sandbox, Some(Sandbox::Missing | Sandbox::NothingRuns(_)));
        let does = commands::about_mode(self.mode, !has_none);
        let said = self.said.as_ref().filter(|(_, until)| *until > self.now).map(|(said, _)| said.as_str());
        let key = self.key_for("mode").unwrap_or_else(|| "/mode".into());
        rules.sheet((foot::mode_name(self.mode), &does, &key), said, marked, width)
    }

    /// Says whether the key was for this page.
    pub(super) fn rules_key(&mut self, key: Key) -> bool {
        let is_one_press = !(key.repeat || key.burst);
        let is_plain = !(key.ctrl || key.alt);
        let Some(page) = &mut self.page else { return false };
        let is_armed = page.quiet.is_armed();
        let About::Rules(rules) = &mut page.about else { return false };
        if let Some(adding) = &mut rules.adding {
            match (key.code, adding.step) {
                (Code::Escape, Step::Words) => {
                    rules.adding = None;
                    TITLE.clone_into(&mut page.title);
                    page.begin();
                }
                (Code::Escape, step) => {
                    adding.step = if step == Step::Place { Step::Does } else { Step::Words };
                    page.begin();
                }
                (Code::Enter, Step::Words) if is_one_press && !adding.field.is_empty() => {
                    (adding.step, adding.problem) = (Step::Does, None);
                    page.begin();
                    page.quiet = Quiet::default();
                }
                (_, Step::Words) => drop(adding.field.key(key)),
                _ => return false,
            }
            return true;
        }
        match key.code {
            Code::Char('a') if is_plain && is_one_press => {
                (rules.adding, rules.problem) = (Some(Adding::new()), None);
                "New rule".clone_into(&mut page.title);
                page.begin();
            }
            Code::Char('u') if is_plain && is_one_press => {
                self.effects
                    .extend(rules.removed.last().cloned().map(RuleOrder::PutBack).map(Effect::ChangeRules));
            }
            Code::Char('x') if is_plain && is_one_press => {
                let Some(row) = rules.in_order().nth(page.selected).cloned() else { return true };
                self.take_rule_away(row, is_armed);
            }
            _ => return false,
        }
        true
    }

    /// One that refuses or asks protects something, so it takes a second press.
    fn take_rule_away(&mut self, row: RuleRow, is_armed: bool) {
        if !row.can_go {
            return self.say("This one can't be removed here");
        }
        let again = Again::RemoveRule(row.clone());
        if row.does != RuleDoes::Allows && !self.is_second(&again) {
            if is_armed {
                self.ask_again(again, &format!("x again removes: {}", row.in_short()));
            }
        } else if is_armed || row.does != RuleDoes::Allows {
            self.effects.push(Effect::ChangeRules(RuleOrder::TakeAway(row)));
        }
    }

    /// What came of an order, and the rules as they count now.
    pub fn rules_changed(&mut self, order: RuleOrder, rows: Vec<RuleRow>, result: Result<(), RuleTrouble>) {
        let may_have_all = self.may_choose(PermissionMode::Bypass);
        let key = self.key_for("mode").unwrap_or_else(|| "/mode".into());
        let Some(page) = &mut self.page else { return };
        let About::Rules(rules) = &mut page.about else { return };
        rules.rows = rows;
        // Another one can stand under the mark now, so it is read again before a key takes it away.
        page.quiet = Quiet::default();
        let trouble = result.err().map(|trouble| match trouble {
            RuleTrouble::Said(words) => words,
            RuleTrouble::TooWide => {
                let more = if may_have_all { format!(", or use Full access for a while with {key}") } else { String::new() };
                let is_about_files = matches!(&order, RuleOrder::Add { rule, .. }
                    if ["Edit", "Write", "NotebookEdit", "apply_patch"].iter().any(|tool| rule.starts_with(tool)));
                let what = if is_about_files {
                    "This rule lets any file be changed, also programs that others start. Name the folder, as in \
                     Edit(~/notes/**)"
                } else {
                    "This rule lets anything run, so you wouldn't be asked about anything any more. Name the command \
                     more closely, as in Bash(python3 build.py)"
                };
                format!("{what}{more}")
            }
        });
        match (order, trouble) {
            // What was typed stays, to be corrected.
            (RuleOrder::Add { .. }, Some(problem)) => {
                if let Some(adding) = &mut rules.adding {
                    (adding.problem, adding.step) = (Some(problem), Step::Words);
                }
            }
            (RuleOrder::Add { does, rule, .. }, None) => {
                (rules.adding, rules.problem) = (None, None);
                TITLE.clone_into(&mut page.title);
                let is_it = |row: &RuleRow| row.rule == rule && row.does == does;
                page.selected = rules.in_order().position(is_it).unwrap_or(0);
                page.was_scrolled = false;
            }
            (_, Some(problem)) => rules.problem = Some(problem),
            (RuleOrder::TakeAway(row), None) => {
                rules.problem = None;
                rules.removed.push(row);
                page.scroll = 0;
            }
            (RuleOrder::PutBack(row), None) => {
                rules.problem = None;
                rules.removed.retain(|removed| *removed != row);
            }
        }
    }

    /// The new one, behind the title, which ends at `from`.
    pub(super) fn draw_rule_field(
        screen: &mut Screen,
        (from, right): (usize, usize),
        row: usize,
        adding: &Adding,
    ) {
        let (line, col) = adding.field.row(right.saturating_sub(from + 1).max(1), rules_page::HINT);
        screen.put_line(from, row, right, &line);
        screen.cursor = Some(((from + col).min(screen.cols() - 1), row));
    }
}
