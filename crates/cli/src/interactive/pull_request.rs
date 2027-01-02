//! The pull request of the branch, and how its checks stand, for the line under the prompt.
//!
//! `gh` is asked with the person's own login. A repository can't make it run anything here, and a
//! computer without `gh` is asked once.

use std::{io::ErrorKind, path::Path, process::Stdio, time::Duration};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_tui::{Inbox, PullRequest};
use serde_json::Value;
use tokio::{
    process::Command,
    sync::watch,
    time::{Instant, sleep, sleep_until, timeout},
};

use super::{folder, own_line::Facts};
use crate::session::no_login_but_its_own;

const PATIENCE: Duration = Duration::from_secs(20);
/// While checks are running, somebody waits for them.
const SOON: Duration = Duration::from_secs(30);
const LATER: Duration = Duration::from_secs(5 * 60);
/// Turns may end quickly one after the other.
const LEAST: Duration = Duration::from_secs(3);

enum Answer {
    Found(PullRequest),
    /// There is none, or it is merged or closed.
    None,
    /// Nobody can say: the network is gone, or nobody is signed in.
    Unknown,
    NoGh,
}

/// Until the session is over.
pub async fn keep(place: String, mut facts: watch::Receiver<Facts>, inbox: Inbox) {
    let place = Path::new(&place);
    let mut shown: Option<(String, PullRequest)> = None;
    loop {
        // A turn that ends while `gh` is asked may have changed the answer.
        let turns = facts.borrow_and_update().turns();
        let branch = folder::branch(place).filter(|name| !["main", "master"].contains(&&**name));
        let found = match &branch {
            Some(_) => ask(place).await,
            None => Answer::None,
        };
        let is_same_branch = shown.as_ref().map(|(branch, _)| branch) == branch.as_ref();
        let now = match found {
            Answer::NoGh => return,
            Answer::Found(pull) => branch.map(|branch| (branch, pull)),
            Answer::Unknown if is_same_branch => shown.clone(),
            Answer::None | Answer::Unknown => None,
        };
        if now != shown {
            inbox.pull_request(now.as_ref().map(|(_, pull)| pull.clone()));
            shown = now;
        }
        let is_running = shown.as_ref().is_some_and(|(_, pull)| pull.running > 0);
        let next = Instant::now() + if is_running { SOON } else { LATER };
        sleep(LEAST).await;
        tokio::select! {
            () = sleep_until(next) => {}
            ended = facts.wait_for(|facts| facts.turns() != turns) => if ended.is_err() { return },
        }
    }
}

async fn ask(place: &Path) -> Answer {
    let mut command = Command::new("gh");
    no_login_but_its_own(command.as_std_mut());
    command
        .args(["pr", "view", "--json", "number,state,url,statusCheckRollup"])
        .current_dir(place)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        // For the Git that `gh` starts.
        .envs([("GIT_CONFIG_COUNT", "2"), ("GIT_OPTIONAL_LOCKS", "0")])
        .envs([("GIT_CONFIG_KEY_0", "core.fsmonitor"), ("GIT_CONFIG_VALUE_0", "false")])
        .envs([("GIT_CONFIG_KEY_1", "core.hooksPath"), ("GIT_CONFIG_VALUE_1", "/dev/null")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    let output = match timeout(PATIENCE, async {
        blinkcode_api::Start::start(&mut command)?.wait_with_output().await
    })
    .await
    {
        Ok(Ok(output)) => output,
        Ok(Err(error)) if error.kind() == ErrorKind::NotFound => return Answer::NoGh,
        _ => return Answer::Unknown,
    };
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return if why.contains("no pull requests found") { Answer::None } else { Answer::Unknown };
    }
    serde_json::from_slice(&output.stdout).map_or(Answer::Unknown, |answer| read(&answer))
}

fn read(answer: &Value) -> Answer {
    let (Some(number), Some(state)) = (answer["number"].as_u64(), answer["state"].as_str()) else {
        return Answer::Unknown;
    };
    if state != "OPEN" {
        return Answer::None;
    }
    let url = answer["url"].as_str().unwrap_or_default().to_owned();
    let mut pull = PullRequest { number, url, passed: 0, failed: 0, running: 0 };
    for check in answer["statusCheckRollup"].as_array().into_iter().flatten() {
        // A check has a conclusion when it is over. The older kind has only a state.
        let how = [&check["conclusion"], &check["state"]].into_iter().filter_map(Value::as_str);
        match how.into_iter().find(|how| !how.is_empty()) {
            Some("SUCCESS") => pull.passed += 1,
            // It says nothing about the code.
            Some("NEUTRAL" | "SKIPPED") => {}
            None | Some("PENDING" | "EXPECTED") => pull.running += 1,
            Some(_) => pull.failed += 1,
        }
    }
    Answer::Found(pull)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_of_both_kinds_are_counted() {
        let answer = serde_json::json!({
            "number": 7, "state": "OPEN", "url": "https://github.com/a/b/pull/7",
            "statusCheckRollup": [
                {"status": "COMPLETED", "conclusion": "SUCCESS"},
                {"status": "COMPLETED", "conclusion": "SKIPPED"},
                {"status": "IN_PROGRESS", "conclusion": ""},
                {"status": "COMPLETED", "conclusion": "TIMED_OUT"},
                {"state": "SUCCESS"}, {"state": "PENDING"}, {"state": "ERROR"},
            ],
        });
        let Answer::Found(pull) = read(&answer) else { panic!("{answer}") };
        assert_eq!((pull.number, pull.passed, pull.failed, pull.running), (7, 2, 2, 2));
        let nothing_ran = serde_json::json!({
            "number": 7, "state": "OPEN",
            "statusCheckRollup": [{"conclusion": "SKIPPED"}, {"conclusion": "NEUTRAL"}],
        });
        let Answer::Found(pull) = read(&nothing_ran) else { panic!("{nothing_ran}") };
        assert_eq!((pull.passed, pull.failed, pull.running), (0, 0, 0), "nothing has passed");
        let merged = serde_json::json!({"number": 7, "state": "MERGED"});
        assert!(matches!(read(&merged), Answer::None));
    }
}
