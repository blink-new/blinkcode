//! What a question says about a whole line. A yes lets all of it happen, so the most serious part comes first, and
//! code that runs beside it isn't left out.

use blinkcode_protocol::PermissionMode;

use super::{Answer, BY_MODE, Finding, Hold, Opens, UNKEPT, View, named, sentence, with_more};
use crate::{
    deeds::deletes,
    judge::{Effect, GOES_ONLINE, Judged, Via, shown_word},
    starts::starts,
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

    /// Whether the hosts that it opens are all there is to say about this part.
    fn is_about_hosts(self, part: &Judged, finding: &Finding) -> bool {
        let opening = self.opening(std::slice::from_ref(part), finding.opens.clone());
        opening.is_some_and(|opening| opening.why == finding.why)
    }

    /// `asks`: the parts that need a yes, each with its reason and the most serious first. `opens`: what a yes opens
    /// for the whole line.
    pub(super) fn about_all(
        self,
        mode: PermissionMode,
        judged: &[Judged],
        asks: &[(usize, Finding)],
        opens: &Opens,
    ) -> String {
        let is_by_mode = |finding: &Finding| finding.why.ends_with(BY_MODE);
        let (by_mode, others): (Vec<_>, Vec<_>) = asks.iter().partition(|(_, finding)| is_by_mode(finding));
        let mut told: Vec<String> = Vec::new();

        let named_if_one_of_many = |part: &str, why: &str| {
            if judged.len() == 1 { why.to_owned() } else { named(part, why) }
        };
        // One part that can't work inside takes the whole line with it. What that means is said once.
        let mut means = (judged.len() > 1).then_some(ALL_LEAVES);
        let goes_out = self.hold(mode, judged, &[]) == Hold::Outside;
        let out = judged.iter().find(|part| goes_out && self.leaves(part));
        let behind_why = |index: usize, finding: &Finding| {
            let part = Some(&judged[index]).filter(|part| self.leaves(part))?;
            finding.why.strip_prefix(&self.why_outside(part)).map(str::to_owned)
        };

        // Settings that can't be read are one reason for all parts, and the same part twice needs one. Two that were
        // cut to the same letters look like one, so they are counted.
        let says_it =
            |index: usize, finding: &Finding| behind_why(index, finding).is_some() || finding.why == UNKEPT;
        let mut all: Vec<Reason<'_>> = Vec::new();
        for (index, finding) in others.iter().copied() {
            let part = &judged[*index].shown;
            if self.is_about_hosts(&judged[*index], finding) {
                continue;
            }
            let known = named_if_one_of_many(part, &finding.why);
            let is_way_out = out.is_some_and(|out| out.shown == *part) && says_it(*index, finding);
            // The same reason for another part is said once, with both parts.
            if let Some(same) = all.iter_mut().find(|reason| reason.finding.why == finding.why) {
                same.is_way_out |= is_way_out;
                let part = format!("`{}`", both_ends(part));
                if same.known != known && !same.others.contains(&part) {
                    same.others.push(part);
                }
                continue;
            }
            let why = match behind_why(*index, finding).filter(|_| judged.len() > 1) {
                Some(more) => {
                    format!("{}{more}", with_more(self.needs_outside(&judged[*index]), means.take()))
                }
                None => finding.why.clone(),
            };
            let whole = named_if_one_of_many(part, &why);
            all.push(Reason { known, whole, index: *index, finding, is_way_out, others: Vec::new() });
        }
        let mut shown: Vec<(String, usize, &Finding)> = Vec::new();
        for reason in &all {
            let part = &judged[reason.index].shown;
            let short = match judged.len() {
                1 => reason.whole.clone(),
                _ => reason.whole.replacen(&format!("`{part}`"), &format!("`{}`", both_ends(part)), 1),
            };
            let short = match &reason.others[..] {
                [] => short,
                others => {
                    // Names that were cut to the same letters are counted.
                    let new: Vec<String> =
                        others.iter().filter(|other| !short.contains(&***other)).cloned().collect();
                    let most = if new.len() == NAMES + 1 { NAMES + 1 } else { NAMES };
                    let names = counted(others.len(), without_twins(new, most), "command");
                    format!("{} The same goes for {}", sentence(&short), listed(&names))
                }
            };
            if shown.len() < REASONS && !shown.iter().any(|(known, ..)| *known == short) {
                shown.push((short, reason.index, reason.finding));
            }
        }
        let mut more = all.len() - shown.len();
        if let Some(part) = out.filter(|_| !shown.iter().any(|(_, index, finding)| says_it(*index, finding)))
        {
            more -= usize::from(all.iter().any(|reason| reason.is_way_out));
            let why = match judged.len() {
                1 => self.why_outside(part),
                _ => with_more(self.needs_outside(part), Some(ALL_LEAVES)),
            };
            told.push(named_if_one_of_many(&both_ends(&part.shown), &why));
        }
        let started = judged
            .iter()
            .filter(|_| out.is_some())
            .filter_map(|part| Some((part, starts(part, &self.engine.places)?)))
            .find(|(_, starts)| {
                !shown.iter().any(|(_, index, finding)| {
                    finding.why.starts_with(&with_more(self.why_outside(&judged[*index]), Some(starts)))
                })
            });
        let mut reasons: Vec<String> = shown.into_iter().map(|(short, ..)| short).collect();
        // The hosts stand first, or behind what is more serious.
        if let Some(opening) = self.opening(judged, opens.clone()) {
            let openers: Vec<usize> = asks
                .iter()
                .filter(|(_, finding)| !finding.opens.is_empty())
                .map(|(index, _)| *index)
                .collect();
            let opening = match openers.as_slice() {
                [only] => named_if_one_of_many(&both_ends(&judged[*only].shown), &opening.why),
                _ => opening.why,
            };
            let is_first = asks.first().is_some_and(|(_, finding)| !finding.opens.is_empty());
            reasons.insert(if is_first { 0 } else { reasons.len().min(1) }, opening);
        }
        told.extend(reasons);
        if more > 0 {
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
        told.extend(started.map(|(part, starts)| named_if_one_of_many(&both_ends(&part.shown), &starts)));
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
        match told.as_slice() {
            [only] => only.clone(),
            all => all.iter().map(|text| sentence(text)).collect::<Vec<_>>().join(" "),
        }
    }

    /// Code of these parts could do anything, and no reason has named it.
    fn runs_besides(self, judged: &[Judged], is_told: impl Fn(usize) -> bool) -> Vec<String> {
        let starts_another =
            |index: usize| judged.iter().any(|part| part.outer.is_some_and(|(outer, _)| outer == index));
        let mut names: Vec<Code> = Vec::new();
        for (index, part) in judged.iter().enumerate() {
            let runs_code =
                part.effect == Effect::Unsure && part.why != GOES_ONLINE && !part.words.is_empty();
            let has_more = runs_code && !deletes(part) && !self.leaves(part);
            let name = code_of(part);
            if has_more && !is_told(index) && !starts_another(index) && !names.contains(&name) {
                names.push(name);
            }
        }
        let shown = names.iter().map(|name| match name {
            Code::In(language) => format!("{language} code"),
            Code::Command(name) => format!("`{}`", both_ends(name)),
        });
        counted(names.len(), without_twins(shown.collect(), usize::MAX), "program")
    }

    /// The files about which the mode asks, as they are written.
    fn files_of<'a>(
        self,
        mode: PermissionMode,
        parts: impl Iterator<Item = &'a Judged>,
        deleted: bool,
    ) -> Vec<String> {
        let mut names: Vec<&str> = Vec::new();
        for part in parts {
            for file in part.files.iter().filter(|file| file.writes && file.via != Via::Perhaps) {
                let is_deleted = file.via == Via::Argument && deletes(part);
                let is_asked = is_deleted == deleted && self.file(mode, file, None).level == Answer::Ask;
                if is_asked && !names.contains(&&*file.shown) {
                    names.push(&file.shown);
                }
            }
        }
        // One more can stand there itself.
        let most = if names.len() == NAMES + 1 { NAMES + 1 } else { NAMES };
        let shown = names.iter().map(|name| as_a_name(name)).collect();
        counted(names.len(), without_twins(shown, most), "file")
    }
}

/// Why some parts of a line need a yes.
struct Reason<'a> {
    /// With the name of the part, as it is told without what it means for the line.
    known: String,
    whole: String,
    index: usize,
    finding: &'a Finding,
    /// It is why the line leaves, which is told in any case.
    is_way_out: bool,
    /// More parts that need it for the same reason.
    others: Vec<String>,
}

const OUTSIDE: &str = "outside the sandbox";
const ALL_LEAVES: &str =
    "so all of this would run outside, where it can read and change whatever you can, your keys too";

/// What runs beside the parts that need a yes: `Python code`, or a command by its name: `make`, `npm test`.
#[derive(PartialEq)]
enum Code {
    In(&'static str),
    Command(String),
}

fn code_of(part: &Judged) -> Code {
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
        return Code::In(language);
    }
    let count = part.named_by.unwrap_or(1).clamp(1, 3).min(part.words.len());
    Code::Command(part.words[..count].iter().map(shown_word).collect::<Vec<_>>().join(" "))
}

/// The first `most` of them. Two that were cut to the same letters look like one, so only one of them stays, and
/// whoever calls this counts the others.
fn without_twins(shown: Vec<String>, most: usize) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for text in shown {
        if kept.len() < most && !kept.contains(&text) {
            kept.push(text);
        }
    }
    kept
}

/// With how many there are besides: `2 more files`.
fn counted(all: usize, mut kept: Vec<String>, what: &str) -> Vec<String> {
    match all - kept.len() {
        0 => {}
        1 => kept.push(format!("1 more {what}")),
        more => kept.push(format!("{more} more {what}s")),
    }
    kept
}

/// The beginning and the end of what is too long for a sentence: names differ at their end.
fn both_ends(text: &str) -> String {
    const START: usize = 30;
    const END: usize = 29;
    let line = text.lines().next().unwrap_or_default();
    let more = if line.len() == text.len() { "" } else { "…" };
    let letters: Vec<char> = line.chars().collect();
    if letters.len() <= START + END + 1 {
        return format!("{line}{more}");
    }
    let (start, end) = (&letters[..START], &letters[letters.len() - END..]);
    format!("{}…{}{more}", start.iter().collect::<String>(), end.iter().collect::<String>())
}

/// A name can hold words that read like ours. Then it stands in quotes.
fn as_a_name(name: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-~@+=:%#*?[]{}()$…".contains(c);
    let name = both_ends(name);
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
