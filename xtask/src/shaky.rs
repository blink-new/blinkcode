//! What passed only the second time in a run of nextest, for the summary of a job in CI.

/// Lines of Markdown, or nothing when every test passed at once. `report` is the JUnit file.
pub fn shaky(report: &str) -> String {
    let cases = report.split("<testcase ").skip(1).filter(|case| {
        let case = case.split("</testcase>").next().unwrap_or_default();
        case.contains("<flakyFailure") || case.contains("<flakyError")
    });
    let names: Vec<String> = cases
        .map(|case| {
            let value = |name: &str| {
                let rest = case.split_once(&format!("{name}=\""))?.1;
                rest.split_once('"').map(|(value, _)| value.to_owned())
            };
            // `name` is also the end of `classname`, so the first of both has to be the right one.
            let (name, group) = (value("name"), value("classname"));
            format!("- `{} {}`\n", group.unwrap_or_default(), name.unwrap_or_default())
        })
        .collect();
    if names.is_empty() {
        return String::new();
    }
    format!("### Passed only the second time\n\nPlease find out why.\n\n{}\n", names.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As nextest writes it.
    #[test]
    fn a_test_that_needed_a_second_try_is_named() {
        let report = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="3" failures="1" errors="0">
    <testsuite name="blinkcode::screen" tests="2" failures="0">
        <testcase name="the_first" classname="blinkcode::screen" timestamp="2026-01-01T00:00:00Z" time="0.6">
        </testcase>
        <testcase name="the_second" classname="blinkcode::screen" timestamp="2026-01-01T00:00:00Z" time="0.6">
            <flakyFailure timestamp="2026-01-01T00:00:00Z" time="0.5" message="x" type="test failure">x</flakyFailure>
        </testcase>
    </testsuite>
    <testsuite name="blinkcode::sandbox" tests="1" failures="1">
        <testcase name="the_third" classname="blinkcode::sandbox" timestamp="2026-01-01T00:00:00Z" time="0.6">
            <failure type="test failure">x</failure>
        </testcase>
    </testsuite>
</testsuites>"#;
        let said = shaky(report);
        assert!(said.contains("- `blinkcode::screen the_second`\n"), "{said}");
        assert!(!said.contains("the_first") && !said.contains("the_third"), "{said}");
        assert_eq!(shaky("<testsuites></testsuites>"), "");
    }
}
