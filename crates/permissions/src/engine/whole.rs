//! What a question says about a whole line. A yes lets all of it happen, so the most serious part comes first, and
//! code that runs beside it isn't left out.

use blinkcode_protocol::PermissionMode;

use super::{Answer, BY_MODE, Finding, View, name_the_part, sentence, short};
use crate::{
    deeds::deletes,
    judge::{Effect, GOES_ONLINE, Judged, Via, shown_word},
};

/// Names of files that a sentence can hold.
const NAMES: usize = 3;
/// More reasons than these nobody reads.
const REASONS: usize = 3;

impl View<'_> {
    /// Which of two parts that need a yes is told first: what destroys, what only a person may allow, what leaves
    /// the sandbox. Else the first of the line.
    pub(super) fn weight(self, part: &Judged, finding: &Finding) -> impl Ord + use<> {
        (finding.destructive, finding.answered_by, self.leaves(part))
    }

    /// `asks`: the parts that need a yes, each with its reason and the most serious first.
    pub(super) fn about_all(
        self,
        mode: PermissionMode,
        judged: &[Judged],
        asks: &[(usize, Finding)],
    ) -> String {
        let is_by_mode = |finding: &Finding| finding.why.ends_with(BY_MODE);
        let (by_mode, others): (Vec<_>, Vec<_>) = asks.iter().partition(|(_, finding)| is_by_mode(finding));
        let mut told: Vec<String> = Vec::new();

        let out = judged.iter().find(|part| self.leaves(part));
        if let Some(part) = out.filter(|_| !others.iter().any(|(_, finding)| finding.why.contains(OUTSIDE))) {
            let why = if part.why == GOES_ONLINE { "needs the network" } else { "can't work in the sandbox" };
            told.push(format!(
                "`{}` {why}, so all of this runs {OUTSIDE} after approval",
                short(&part.shown)
            ));
        }
        told.extend(others.iter().take(REASONS).map(|(index, finding)| match judged {
            [_] => finding.why.clone(),
            _ => name_the_part(&judged[*index].shown, &finding.why),
        }));
        if let more @ 1.. = others.len().saturating_sub(REASONS) {
            let parts = if more == 1 { "part of it needs" } else { "parts of it need" };
            told.push(format!("{more} more {parts} approval"));
        }

        let runs = self.runs_besides(judged, |index| others.iter().any(|(asks, _)| *asks == index));
        let mut does = Vec::new();
        if out.is_some() && !runs.is_empty() {
            let verb = if runs.len() == 1 { "runs" } else { "run" };
            told.push(format!(
                "{} {verb} {OUTSIDE} with it, and can read and change whatever you can",
                listed(&runs)
            ));
        } else if !runs.is_empty() {
            does.push(format!("runs {}", listed(&runs)));
        }
        for (verb, is_wanted) in [("deletes", true), ("changes", false)] {
            let parts = by_mode.iter().map(|(index, _)| &judged[*index]);
            let files = self.files_of(mode, parts, is_wanted);
            if !files.is_empty() {
                does.push(format!("{verb} {}", listed(&files)));
            }
        }
        // A comma where one of them has an "and" in it.
        let does = match does.as_slice() {
            [start @ .., last] if runs.len() > 1 && !start.is_empty() => {
                format!("{}, and {last}", start.join(", "))
            }
            all => listed(all),
        };
        if told.is_empty() {
            return format!("this command {does}, {BY_MODE}");
        }
        told.extend((!does.is_empty()).then(|| format!("it also {does}")));
        // Settings that can't be read are the reason for each part.
        let mut known = std::collections::BTreeSet::new();
        told.retain(|text| known.insert(text.clone()));
        match told.as_slice() {
            [only] => only.clone(),
            all => all.iter().map(|text| sentence(text)).collect::<Vec<_>>().join(" "),
        }
    }

    /// Code of these parts could do anything, and no reason has named it.
    fn runs_besides(self, judged: &[Judged], is_told: impl Fn(usize) -> bool) -> Vec<String> {
        let starts_another =
            |index: usize| judged.iter().any(|part| part.outer.is_some_and(|(outer, _)| outer == index));
        let mut names: Vec<String> = Vec::new();
        for (index, part) in judged.iter().enumerate() {
            let runs_code =
                part.effect == Effect::Unsure && part.why != GOES_ONLINE && !part.words.is_empty();
            let has_more = runs_code && !deletes(part) && !self.leaves(part);
            let name = code_of(part);
            if has_more && !is_told(index) && !starts_another(index) && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// The files about which the mode asks, as they are written.
    fn files_of<'a>(
        self,
        mode: PermissionMode,
        parts: impl Iterator<Item = &'a Judged>,
        deleted: bool,
    ) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for part in parts {
            for file in part.files.iter().filter(|file| file.writes && file.via != Via::Perhaps) {
                let is_deleted = file.via == Via::Argument && deletes(part);
                let is_asked = is_deleted == deleted && self.file(mode, file, None).level == Answer::Ask;
                let name = as_a_name(&file.shown);
                if is_asked && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        if let more @ 2.. = names.len().saturating_sub(NAMES) {
            names.truncate(NAMES);
            names.push(format!("{more} more files"));
        }
        names
    }
}

const OUTSIDE: &str = "outside the sandbox";

/// `Python code`, or the command by its name: `make`, `npm test`.
fn code_of(part: &Judged) -> String {
    const LANGUAGES: [(&str, &str); 10] = [
        ("python", "Python"),
        ("pypy", "Python"),
        ("ipython", "Python"),
        ("node", "JavaScript"),
        ("ruby", "Ruby"),
        ("perl", "Perl"),
        ("php", "PHP"),
        ("lua", "Lua"),
        ("Rscript", "R"),
        ("osascript", "AppleScript"),
    ];
    let program = part.path.first().map_or("", |program| program.rsplit('/').next().unwrap_or(program));
    // `python3.12`
    let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    if let Some((_, language)) = LANGUAGES.iter().find(|(name, _)| *name == program) {
        return format!("{language} code");
    }
    let count = part.named_by.unwrap_or(1).clamp(1, 3).min(part.words.len());
    let name = part.words[..count].iter().map(shown_word).collect::<Vec<_>>().join(" ");
    format!("`{}`", short(&name))
}

/// A name can hold words that read like ours. Then it stands in quotes.
fn as_a_name(name: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-~@+=:%#*?[]{}()$…".contains(c);
    let name = short(name);
    if name.chars().all(is_plain) { name } else { format!("'{name}'") }
}

/// `a, b and c`
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [start @ .., last] => format!("{} and {last}", start.join(", ")),
    }
}
