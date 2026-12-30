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
        for number in (1..last).filter(|number| !numbers.contains_key(number)) {
            let id = ids::write(kind, number);
            say(place, format!("{id} is gone. Put it back, or list it in not-planned.md with the reason"));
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
    /// Tested inside its crate, but by no test that starts the program. For a person the feature is
    /// still missing.
    Inside(Vec<&'a Test>),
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

    /// Any test can prove an edge case. A feature needs one that starts the program.
    pub fn state(&self, row: &Row) -> State<'a> {
        let feature = !row.tier.is_empty();
        if let Some(tests) = self.naming(row, feature) {
            State::Proved(tests)
        } else if let Some(tests) = self.naming(row, false) {
            State::Inside(tests)
        } else {
            State::Missing
        }
    }

    /// The tests that name a row. Naming one source of a feature proves that part of it, so the
    /// feature is proved once all of its sources are named.
    fn naming(&self, row: &Row, program: bool) -> Option<Vec<&'a Test>> {
        let naming = |id: &str| -> Vec<&'a Test> {
            let tests = self.by_id.get(id).into_iter().flatten().copied();
            tests.filter(|test| test.program || !program).collect()
        };
        let own = naming(&row.id);
        if !own.is_empty() {
            return Some(own);
        }
        let parts: Vec<_> = row.sources.iter().map(|id| naming(id)).collect();
        if parts.is_empty() || parts.iter().any(Vec::is_empty) {
            return None;
        }
        let mut tests: Vec<&Test> = parts.into_iter().flatten().collect();
        tests.sort_by_key(|test| (&test.place.file, test.place.line));
        tests.dedup_by_key(|test| (&test.place.file, test.place.line));
        Some(tests)
    }

    /// How many sources of a feature some test names.
    pub fn named(&self, row: &Row) -> usize {
        row.sources.iter().filter(|id| self.by_id.contains_key(id.as_str())).count()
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
            State::Inside(_) => "inside",
            State::Missing => "missing",
        }
    }

    #[test]
    fn a_feature_is_proved_by_its_own_id_or_by_all_of_its_sources() {
        let feature = &sound().features[0];
        assert_eq!(state(feature, &[test(&["F-0001"])]), "proved");
        assert_eq!(state(feature, &[test(&["CC-001"])]), "missing");
        assert_eq!(state(feature, &[test(&["CC-001"]), test(&["CX-001"])]), "proved");
        assert_eq!(state(feature, &[Test { skipped: true, ..test(&["F-0001"]) }]), "missing");
    }

    #[test]
    fn a_feature_needs_a_test_that_starts_the_program_and_an_edge_case_doesnt() {
        let ledger = sound();
        let inside = |ids: &[&str]| Test { program: false, ..test(ids) };
        assert_eq!(state(&ledger.features[0], &[inside(&["F-0001"])]), "inside");
        assert_eq!(state(&ledger.features[0], &[inside(&["CC-001"]), test(&["CX-001"])]), "inside");
        assert_eq!(state(&ledger.edges[0], &[inside(&["TUI-001"])]), "proved");
    }
}
