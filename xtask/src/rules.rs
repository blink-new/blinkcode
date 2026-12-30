//! What must be true of the tables and the tests, and what the tests prove.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    found::Test,
    ids,
    tables::{Ledger, Listed, Place, Row},
};

#[derive(Debug)]
pub struct Mistake {
    pub place: Place,
    pub text: String,
}

/// Mistakes stop a pull request. A row without a test is none.
pub fn check(ledger: &Ledger, tests: &[Test]) -> Vec<Mistake> {
    let mut mistakes: Vec<Mistake> = ledger
        .unreadable
        .iter()
        .map(|(place, text)| Mistake { place: place.clone(), text: text.clone() })
        .collect();
    let mut say = |place: &Place, text: String| mistakes.push(Mistake { place: place.clone(), text });

    // Each id stands once, in a table or among what isn't planned.
    let mut used: BTreeMap<&str, &Place> = BTreeMap::new();
    let rows = || ledger.features.iter().chain(&ledger.edges);
    let ids = rows().flat_map(|row| std::iter::once(&row.id).chain(&row.sources).map(|id| (id, &row.place)));
    for (id, place) in ids.chain(ledger.not_planned.iter().map(|listed| (&listed.id, &listed.place))) {
        if let Some(first) = used.insert(id, place) {
            say(
                place,
                format!("{id} already stands in {}:{}. Each id has one place", show(first), first.line),
            );
        }
    }

    // No source is forgotten and none is made up.
    let sources: BTreeSet<&str> = ledger.sources.iter().map(|listed| listed.id.as_str()).collect();
    for Listed { id, place } in &ledger.sources {
        if !used.contains_key(id.as_str()) {
            say(
                place,
                format!(
                    "no feature has the source {id}. Add it to one, or to not-planned.md with the reason"
                ),
            );
        }
    }
    let ours = |id: &str| ids::parse(id).is_some_and(|(kind, _)| kind == "F" || ids::EDGES.contains(&kind));
    for (id, place) in &used {
        if !ours(id) && !sources.contains(id) {
            say(place, format!("{id} is no source in sources.md"));
        }
    }

    // A row can't be dropped in silence: the numbers of each kind have no gap.
    for kind in ["F"].iter().chain(&ids::EDGES) {
        let numbers: BTreeMap<u32, &Place> = used
            .iter()
            .filter_map(|(id, place)| {
                ids::parse(id).filter(|(found, _)| found == kind).map(|(_, n)| (n, *place))
            })
            .collect();
        let Some((&last, place)) = numbers.last_key_value() else { continue };
        let gone: Vec<String> = (1..last)
            .filter(|number| !numbers.contains_key(number))
            .map(|number| ids::write(kind, number))
            .collect();
        if let Some(first) = gone.first() {
            let more = if gone.len() > 1 { format!(", like {} more", gone.len() - 1) } else { String::new() };
            let last = ids::write(kind, last);
            say(
                place,
                format!(
                    "{first} is gone{more}. Put it back, or list it in not-planned.md with the reason. The \
                     highest number is {last}, and a new row takes the next one"
                ),
            );
        }
    }

    let planned: BTreeSet<&str> =
        rows().flat_map(|row| std::iter::once(&row.id).chain(&row.sources)).map(String::as_str).collect();
    let mut ranked = BTreeSet::new();
    for Listed { id, place } in &ledger.most_used {
        if !planned.contains(id.as_str()) || !ranked.insert(id) {
            say(place, format!("{id} is no feature, or stands here twice"));
        }
    }

    for test in tests {
        for id in test.ids.iter().filter(|id| !planned.contains(id.as_str())) {
            let name = &test.name;
            let hint = ids::parse(id).map(|(kind, number)| ids::write(kind, number)).unwrap_or_default();
            let text = if used.contains_key(id.as_str()) {
                "which isn't planned; not-planned.md says why. Take the id out of the test, or move the row \
                 back into a table"
                    .into()
            } else if hint != *id && planned.contains(hint.as_str()) {
                format!("which is in no table. Did you mean {hint}?")
            } else {
                "which is in no table. Look for the right one in docs/parity/ and docs/edge-cases/, or add a \
                 row with the next free number"
                    .into()
            };
            say(&test.place, format!("the test `{name}` names {id}, {text}"));
        }
    }
    mistakes
}

fn show(place: &Place) -> String {
    place.file.display().to_string().replace('\\', "/")
}

/// What the tests say about a row.
pub enum State<'a> {
    Proved(Vec<&'a Test>),
    /// Tests name the feature or one of its sources, but none that starts the program names the
    /// feature. For a person it is still missing.
    Begun(Vec<&'a Test>),
    Missing,
}

pub struct Proofs<'a> {
    by_id: BTreeMap<&'a str, Vec<&'a Test>>,
}

impl<'a> Proofs<'a> {
    pub fn new(tests: &'a [Test]) -> Self {
        let mut by_id: BTreeMap<&str, Vec<&Test>> = BTreeMap::new();
        for test in tests.iter().filter(|test| !test.skipped) {
            for id in &test.ids {
                by_id.entry(id).or_default().push(test);
            }
        }
        Self { by_id }
    }

    /// Any test can prove an edge case. A feature needs one that starts the program and names the
    /// feature itself: who names it has read what its test must see.
    pub fn state(&self, row: &Row) -> State<'a> {
        let naming = |id: &String| self.by_id.get(id.as_str()).into_iter().flatten().copied();
        let feature = !row.tier.is_empty();
        let proving: Vec<&Test> = naming(&row.id).filter(|test| test.program || !feature).collect();
        if !proving.is_empty() {
            return State::Proved(proving);
        }
        let mut begun: Vec<&Test> = std::iter::once(&row.id).chain(&row.sources).flat_map(naming).collect();
        begun.sort_by_key(|test| (&test.place.file, test.place.line));
        begun.dedup_by_key(|test| (&test.place.file, test.place.line));
        if begun.is_empty() { State::Missing } else { State::Begun(begun) }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn place(file: &str) -> Place {
        Place { file: PathBuf::from(file), line: 1 }
    }

    fn row(id: &str, sources: &[&str]) -> Row {
        Row {
            owner: "cli".into(),
            tier: if id.starts_with("F-") { "core".into() } else { String::new() },
            id: id.into(),
            what: "Start".into(),
            sources: sources.iter().map(ToString::to_string).collect(),
            place: place("docs/parity/cli.md"),
        }
    }

    fn listed(id: &str) -> Listed {
        Listed { id: id.into(), place: place("docs/parity/sources.md") }
    }

    fn test(ids: &[&str]) -> Test {
        Test {
            home: "cli".into(),
            name: "it_starts".into(),
            place: place("crates/cli/tests/start.rs"),
            ids: ids.iter().map(ToString::to_string).collect(),
            program: true,
            skipped: false,
        }
    }

    /// Two features from three sources, two edge cases, and nothing wrong.
    fn sound() -> Ledger {
        Ledger {
            features: vec![row("F-0001", &["CC-001", "CX-001"]), row("F-0002", &[])],
            edges: vec![row("TUI-001", &[]), row("TUI-002", &[])],
            not_planned: vec![listed("CC-002")],
            sources: ["CC-001", "CC-002", "CX-001"].map(listed).into(),
            most_used: vec![listed("F-0002")],
            unreadable: Vec::new(),
        }
    }

    #[track_caller]
    fn one_mistake(ledger: &Ledger, tests: &[Test], text: &str) {
        let mistakes = check(ledger, tests);
        assert_eq!(mistakes.len(), 1, "{mistakes:?}");
        assert!(mistakes[0].text.contains(text), "{}", mistakes[0].text);
    }

    #[test]
    fn a_missing_test_is_no_mistake() {
        assert!(check(&sound(), &[]).is_empty());
        assert!(check(&sound(), &[test(&["F-0001", "CX-001", "TUI-002"])]).is_empty());
    }

    #[test]
    fn each_source_stands_exactly_once() {
        let mut twice = sound();
        twice.features[1].sources.push("CC-002".into());
        one_mistake(&twice, &[], "already stands in");
        let mut forgotten = sound();
        forgotten.not_planned.clear();
        one_mistake(&forgotten, &[], "no feature has the source CC-002");
        let mut made_up = sound();
        made_up.features[1].sources.push("OC-900".into());
        one_mistake(&made_up, &[], "OC-900 is no source");
    }

    #[test]
    fn a_row_cant_be_dropped_in_silence() {
        let mut ledger = sound();
        ledger.edges.remove(0);
        one_mistake(&ledger, &[], "TUI-001 is gone");
        ledger.not_planned.push(listed("TUI-001"));
        assert!(check(&ledger, &[]).is_empty());
        ledger.edges[0].id = "TUI-900".into();
        one_mistake(&ledger, &[], "TUI-002 is gone, like 897 more");
    }

    #[test]
    fn a_test_that_names_a_wrong_id_is_told_the_right_one() {
        one_mistake(&sound(), &[test(&["TUI-2"])], "Did you mean TUI-002?");
        one_mistake(&sound(), &[test(&["TUI-003"])], "in no table");
        one_mistake(&sound(), &[test(&["CC-002"])], "isn't planned");
    }

    fn state(row: &Row, tests: &[Test]) -> &'static str {
        match Proofs::new(tests).state(row) {
            State::Proved(_) => "proved",
            State::Begun(_) => "begun",
            State::Missing => "missing",
        }
    }

    #[test]
    fn only_its_own_id_in_a_test_that_starts_the_program_proves_a_feature() {
        let feature = &sound().features[0];
        assert_eq!(state(feature, &[test(&["F-0001"])]), "proved");
        assert_eq!(state(feature, &[test(&["CC-001", "CX-001"])]), "begun");
        assert_eq!(state(feature, &[Test { program: false, ..test(&["F-0001"]) }]), "begun");
        assert_eq!(state(feature, &[Test { skipped: true, ..test(&["F-0001"]) }]), "missing");
        assert_eq!(state(feature, &[test(&["F-0002"])]), "missing");
    }

    #[test]
    fn any_test_proves_an_edge_case() {
        let edge = &sound().edges[0];
        assert_eq!(state(edge, &[Test { program: false, ..test(&["TUI-001"]) }]), "proved");
        assert_eq!(state(edge, &[test(&["TUI-002"])]), "missing");
    }
}
