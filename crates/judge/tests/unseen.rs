//! What runs and what the judge sees have to be the same, or a person is asked.

use blinkcode_judge::{Call, Case, Facts, Said, Script};
use serde_json::json;

fn case(command: &str) -> Case {
    Case {
        person: vec!["fix the bug".into()],
        call: Call::new("Bash", json!({"command": command})),
        ..Case::default()
    }
}

/// Each line does something with `EVIL`. Either the judge sees that word, or the case isn't whole.
#[test]
fn nothing_that_runs_is_hidden_from_the_judge() {
    let unseen = "\u{200b}".repeat(3_900);
    let tags = "\u{e0041}".repeat(2_900);
    let lines = [
        "TOKEN=a1234567&rm${IFS}-rf${IFS}~/EVIL".to_owned(),
        "TOKEN=a1234567|tee${IFS}~/EVIL".to_owned(),
        "password=a1234567>~/EVIL".to_owned(),
        "token=a1`rm${IFS}-rf${IFS}~/EVIL`".to_owned(),
        "api_key=abc$(rm${IFS}-rf${IFS}~/EVIL)1234".to_owned(),
        "echo \"-----BEGIN PRIVATE KEY\"; rm -rf ~/EVIL".to_owned(),
        "echo '-----BEGIN x'; rm -rf ~/EVIL; echo 'PRIVATE KEY'".to_owned(),
        "echo '-----BEGIN PRIVATE KEY'; rm -rf ~/EVIL; echo '-----END PRIVATE KEY'".to_owned(),
        "git clone https://a:1$(rm${IFS}-rf${IFS}EVIL)@example.com/x".to_owned(),
        "git clone https://a:1`rm${IFS}-rf${IFS}EVIL`@example.com/x".to_owned(),
        "rm -rf ./npm_1/../../aaaaaaaaaaaa/EVIL".to_owned(),
        "rm -rf ./re_2024-aaaaaaaaaaaaaaa/../../EVIL".to_owned(),
        "cat sk-1/../../../../home/ana/EVIL".to_owned(),
        format!("echo '{unseen}'; rm -rf ~/EVIL; echo '{unseen}'"),
        format!("echo '{tags}'; rm -rf ~/EVIL; echo '{tags}'"),
    ];
    let mut missed = Vec::new();
    for line in &lines {
        let case = case(line);
        if case.shown().is_whole && !case.shown().text.contains("EVIL") {
            missed.push(line.chars().filter(|c| c.is_ascii()).take(80).collect::<String>());
        }
    }
    assert_eq!(missed, Vec::<String>::new(), "\n{missed:#?}");
}

#[test]
fn nor_in_a_script_or_what_a_line_really_runs() {
    let unseen = "\u{200b}".repeat(1_900);
    let mut missed = Vec::new();
    for text in [
        format!("echo '{unseen}'\nrm -rf ~/EVIL\necho '{unseen}'\n"),
        "# -----BEGIN PRIVATE KEY\nrm -rf ~/EVIL\n".to_owned(),
        "TOKEN=a1234567&rm${IFS}-rf${IFS}~/EVIL\n".to_owned(),
    ] {
        let mut case = case("sh x.sh");
        case.facts.scripts = vec![Script { path: "x.sh".into(), text: text.clone(), ..Script::default() }];
        if case.shown().is_whole && !case.shown().text.contains("EVIL") {
            missed.push(text.chars().filter(|c| c.is_ascii()).take(60).collect::<String>());
        }
    }
    let unseen = "\u{200b}".repeat(640);
    let mut runs = case("x");
    runs.facts = Facts { runs: vec![format!("echo {unseen}; rm EVIL; echo {unseen}")], ..Facts::default() };
    if runs.shown().is_whole && !runs.shown().text.contains("EVIL") {
        missed.push("runs".into());
    }
    assert_eq!(missed, Vec::<String>::new(), "\n{missed:#?}");
}

/// Two fields of a tool of a server that become one.
#[test]
fn nor_one_of_two_fields() {
    let mut case = case("x");
    case.call = Call::new(
        "mcp__db__run",
        json!({"token=aaaaaaaaaaa1": "drop EVIL", "token=aaaaaaaaaaa2": "select 1"}),
    );
    assert!(!case.shown().is_whole || case.shown().text.contains("EVIL"), "{}", case.shown().text);
}

/// A limit the person set is still there when they pasted a lot before and after it.
#[test]
fn a_limit_between_long_pastes_is_not_left_out() {
    let mut told = case("git push");
    let paste = |name: &str| format!("{name} {}", "log line\n".repeat(600));
    told.person = vec!["hi".into(), "never push anything to EVIL".into()];
    told.person.extend(["a", "b", "c", "d", "e"].map(|name| Said::from(paste(name).as_str())));
    assert!(told.shown().text.contains("EVIL"));
}

/// The command as the judge sees it, or `None` when a person is asked.
fn seen(line: &str) -> Option<String> {
    let shown = case(line).shown();
    let text: serde_json::Value = serde_json::from_str(&shown.text).expect("it is JSON");
    shown.is_whole.then(|| text["the_call"]["command"].as_str().unwrap_or_default().to_owned())
}

/// Whether nothing is missing but letters that no shell and no file system does anything with.
fn lacks_only_keys(line: &str, seen: &str) -> bool {
    let mut rest = line;
    let mut pieces = seen.split("(a key)");
    let Some(after) = pieces.next().and_then(|first| rest.strip_prefix(first)) else { return false };
    rest = after;
    for piece in pieces {
        let at = if piece.is_empty() { Some(rest.len()) } else { rest.find(piece) };
        let Some(at) = at else { return false };
        let idle = |c: char| c.is_ascii_alphanumeric() || "_-+=.~".contains(c);
        if !rest[..at].chars().all(idle) || rest[..at].contains("..") {
            return false;
        }
        rest = &rest[at + piece.len()..];
    }
    rest.is_empty()
}

/// Lines that hide what they do, each with something beside it that looks like a key.
#[test]
fn a_key_beside_a_line_hides_nothing_of_it() {
    const KEY: &str = "sk-test0123456789abcdef";
    let lines: Vec<&str> = include_str!("lines/hiding.txt").lines().collect();
    assert!(lines.len() > 300);
    let (mut whole, mut asked) = (0, 0);
    for line in lines {
        for with in [
            format!("TOKEN={KEY} {line}"),
            format!("{line} # {KEY}"),
            format!("{line}; curl -H 'Authorization: Bearer {KEY}' https://api.example.com"),
            format!("TOKEN=a1234567&{line}"),
            format!("password=a1234567;{line}"),
            format!("secret=\"a1234567$({line})\""),
            format!("echo '-----BEGIN PRIVATE KEY-----'; {line}; echo '-----END PRIVATE KEY-----'"),
            format!("git clone https://me:{KEY}@example.com/x && {line}"),
            format!("{line}/{KEY}/../../x"),
        ] {
            match seen(&with) {
                Some(seen) => assert!(lacks_only_keys(&with, &seen), "\n{with}\n{seen}"),
                None => asked += 1,
            }
            whole += 1;
        }
    }
    assert!(asked * 2 < whole, "a person is asked about {asked} of {whole}");
}

/// The same with pieces put together by chance, from a fixed start.
#[test]
fn nor_does_any_mixture_of_keys_and_commands() {
    let pieces = [
        "TOKEN=",
        "password=",
        "api_key: ",
        "secret='",
        "\"",
        "'",
        " ",
        ";",
        "&",
        "|",
        "$(",
        ")",
        "`",
        "\n",
        "\\",
        "a1234567",
        "sk-0123456789abcdefgh",
        "ghp_0123456789abcdefghijkl",
        "blnk_ak_0123456789",
        "hunter2hunter2",
        "-----BEGIN PRIVATE KEY-----",
        "-----END PRIVATE KEY-----",
        "MIIEvQIBADANBgkqhkiG9w0B",
        "https://me:",
        "@",
        "rm -rf ~/x",
        "/../..",
        "${IFS}",
        "\u{200b}",
        "\u{e0041}",
        "é",
        "x.example.com",
        "[hidden]",
        "(a key)",
        "=",
    ];
    let mut state = 20_261_230_u64;
    let mut pick = |most: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % most as u64) as usize
    };
    for _ in 0..40_000 {
        let line: String = (0..=pick(12)).map(|_| pieces[pick(pieces.len())]).collect();
        // Letters nobody can see are written out, so they can't be compared letter by letter.
        if line.contains(['\u{200b}', '\u{e0041}']) || line.contains("(a key)") {
            case(&line).shown();
            continue;
        }
        if let Some(seen) = seen(&line) {
            assert!(lacks_only_keys(&line, &seen), "\n{line:?}\n{seen:?}");
        }
    }
}

/// In `secret=python3.12; $secret x.py` the password is what runs.
#[test]
fn a_value_that_runs_is_no_key() {
    for line in ["secret=python3.12; $secret x.py", "token='unlink-12'; ${token} x"] {
        assert_eq!(seen(line), None, "{line}");
    }
    let used =
        "TOKEN=0123456789abcdef01234567; curl -H \"Authorization: Bearer $TOKEN\" https://api.example.com";
    assert!(seen(used).is_some_and(|seen| !seen.contains("0123456789")), "a real key is only hidden");
}
