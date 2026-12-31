//! Which computers a command wanted to reach, from what it printed when it failed. A command without
//! a network can print anything, so this is told to the model and decides nothing.

use std::sync::LazyLock;

use regex::Regex;

/// More than these say nothing new.
const MOST: usize = 3;

static HOST: LazyLock<Regex> = LazyLock::new(|| {
    // `https://pypi.org/x`, `Could not resolve host: x`, `getaddrinfo ENOTFOUND x`, `lookup x`
    let before = r"(?:https?://(?:[^/\s@]*@)?|resolve host:? '?|(?:ENOTFOUND|EAI_AGAIN|lookup) )";
    Regex::new(&format!(r"{before}([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+)")).expect("a sound pattern")
});

/// The hosts in lines about a failure, each once and in their order.
pub(super) fn hosts(said: &str) -> Vec<&str> {
    const FAILURES: [&str; 9] = [
        "resolve host",
        "ENOTFOUND",
        "EAI_AGAIN",
        "lookup ",
        "ailed to fetch",
        "error sending request",
        "name resolution",
        "unreachable",
        "connect",
    ];
    let mut found: Vec<&str> = Vec::new();
    let lines = said.lines().filter(|line| FAILURES.iter().any(|sign| line.contains(sign)));
    for host in lines.flat_map(|line| HOST.captures_iter(line)).filter_map(|found| found.get(1)) {
        if found.len() < MOST && !found.contains(&host.as_str()) {
            found.push(host.as_str());
        }
    }
    // pip only says which page of its index it wanted.
    let is_pip = |line: &str| line.contains("connection broken by") && line.contains("/simple/");
    if found.is_empty() && said.lines().any(is_pip) {
        found.push("the package index");
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the programs printed it, without a network.
    #[test]
    fn hosts_are_read_from_what_programs_print() {
        for (said, wanted) in [
            (
                "error: Failed to download `packaging==26.4`\n  cause: Request failed after 3 retries in 5.1s\n  \
                 cause: Failed to fetch: `https://files.pythonhosted.org/packages/x.whl`\n  cause: error sending \
                 request for url (https://files.pythonhosted.org/packages/x.whl)",
                &["files.pythonhosted.org"][..],
            ),
            ("curl: (6) Could not resolve host: api.example.com", &["api.example.com"]),
            (
                "fatal: unable to access 'https://github.com/a/b/': Could not resolve host: github.com",
                &["github.com"],
            ),
            (
                "npm error request to https://registry.npmjs.org/x failed, reason: getaddrinfo EAI_AGAIN registry.npmjs.org",
                &["registry.npmjs.org"],
            ),
            (
                "go: example.com/a: Get \"https://proxy.golang.org/x\": dial tcp: lookup proxy.golang.org: no such host",
                &["proxy.golang.org"],
            ),
            (
                "WARNING: Retrying (Retry(total=0, connect=None, read=None, redirect=None, status=None)) after \
                 connection broken by 'NewConnectionError(\"Failed to establish a new connection: [Errno -3] \
                 Temporary failure in name resolution\")': /simple/six/\nERROR: No matching distribution found for six",
                &["the package index"],
            ),
            ("ERROR: No matching distribution found for six-that-is-not-there", &[]),
            ("FAILED test_a.py - see https://docs.pytest.org/en/stable/how-to", &[]),
            ("Read-only file system", &[]),
        ] {
            assert_eq!(hosts(said), wanted, "{said}");
        }
    }
}
