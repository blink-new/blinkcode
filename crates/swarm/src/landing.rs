//! Brings the work of one task onto the result and keeps it only when its check passes there.

use blinkcode_protocol::{
    SwarmTask,
    report::{Check, FileCount},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Change, Claim, Crew, Home, Mode, Place,
    home::with_room,
    proof::{Edited, steering},
    tests_gone,
};

/// Files larger than this have no tests in them that anybody wrote.
const LARGEST_TEST: usize = 2 << 20;
/// So many names are listed.
const NAMED: usize = 20;
/// What a shell says when there is no such command, or it can't be started.
const NOT_THERE: [i32; 2] = [126, 127];

/// How a try to land ended.
#[derive(Debug, PartialEq)]
pub(crate) enum Landing {
    Landed {
        commit: Option<String>,
        files: FileCount,
        check: Option<Check>,
        /// Files it changed that decide what the check runs, so the check proves nothing.
        steers: Vec<String>,
    },
    /// The next in line tries, with this reason and what was printed.
    Returned {
        reason: String,
        output: String,
    },
    /// Its check wanted a port that somebody else had. That can be another worker, where all commands of
    /// this computer share its ports, and says nothing about the work.
    PortTaken,
    /// Something is wrong that no worker can repair.
    Trouble(String),
    Stopped,
}

/// Everything about a try to land.
pub(crate) struct Try<'a> {
    pub home: &'a std::sync::Arc<Home>,
    pub crew: &'a dyn Crew,
    pub task: &'a SwarmTask,
    /// The copy with the work.
    pub copy: String,
    pub result: Place,
    /// There is a check of the whole, which decides where the one of a task can't.
    pub has_whole: bool,
    /// Nobody else is at work, so a port that is taken is no excuse.
    pub is_alone: bool,
    pub stop: &'a CancellationToken,
}

/// Git and the disk are waited for outside the threads that serve everybody.
pub(crate) async fn on_disk<T: Send + 'static>(
    home: &std::sync::Arc<Home>,
    work: impl FnOnce(&Home) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let home = std::sync::Arc::clone(home);
    tokio::task::spawn_blocking(move || work(&home).map_err(|why| with_room(home.folder(), why)))
        .await
        .unwrap_or_else(|_| Err("Something broke inside Blink Code while it worked with files.".into()))
}

/// Whether a program says that it could not have the port it wanted.
fn wants_a_taken_port(output: &str) -> bool {
    output.lines().map(str::to_ascii_lowercase).any(|line| {
        line.contains("eaddrinuse")
            || line.contains("already in use") && (line.contains("address") || line.contains("port "))
    })
}

impl Try<'_> {
    pub async fn land(self) -> Landing {
        self.steps().await.unwrap_or_else(Landing::Trouble)
    }

    async fn steps(&self) -> Result<Landing, String> {
        if !self.task.writes() {
            return self.prove(None, FileCount::default()).await;
        }
        let copy = self.copy.clone();
        let work = on_disk(self.home, move |home| home.work(&copy)).await?;
        if let Some(reason) = self.strayed(&work.changes) {
            return Ok(Landing::Returned { reason, output: String::new() });
        }
        if !self.task.may_remove_tests {
            let changes = work.changes.clone();
            if let Some(gone) = on_disk(self.home, move |home| lost_tests(home, &changes)).await? {
                let reason = format!(
                    "it leaves fewer tests than there were: {gone}. Put them back, and make them pass"
                );
                return Ok(Landing::Returned { reason, output: String::new() });
            }
        }
        let changed = work.changes.iter().map(|change| change.path.as_str());
        let steers = self.task.check.as_deref().map(|check| steering(check, changed)).unwrap_or_default();
        if !steers.is_empty() && !self.has_whole {
            let reason = format!(
                "it changed {}, which decides what its own check runs, so nothing proves the work. Put that back \
                 as it was. If it is part of the task, say so in your last message",
                listed(&steers)
            );
            return Ok(Landing::Returned { reason, output: String::new() });
        }
        let Some(commit) = work.commit else { return self.prove(None, FileCount::default()).await };
        let copy = self.copy.clone();
        let brought = on_disk(self.home, move |home| {
            let before = home.result()?;
            Ok(match home.bring(&commit)? {
                Ok(landed) => {
                    let files = home.count(&before, &landed)?;
                    Ok((landed, files))
                }
                Err(conflict) => {
                    home.renew(&copy, Some(&conflict.merged))?;
                    Err(conflict)
                }
            })
        })
        .await?;
        match brought {
            Ok((landed, files)) => {
                let mut end = self.prove(Some(landed), files).await?;
                if let Landing::Landed { steers: found, check, .. } = &mut end
                    && !steers.is_empty()
                {
                    (*found, *check) = (steers, None);
                }
                Ok(end)
            }
            Err(conflict) => Ok(Landing::Returned {
                reason: format!(
                    "it collides with work that landed before it, in {}. Both sides stand in the file now, \
                     between `<<<<<<<` and `>>>>>>>`. Join them so that nothing of either is lost",
                    listed(&conflict.files)
                ),
                output: conflict.text,
            }),
        }
    }

    /// What it changed that isn't its own.
    fn strayed(&self, changes: &[Change]) -> Option<String> {
        let own: Vec<Claim> = self.task.files.iter().filter_map(|file| Claim::parse(file).ok()).collect();
        let inner =
            |change: &&Change| change.new.as_ref().is_some_and(|entry| entry.mode == Mode::Repository);
        if let Some(change) = changes.iter().find(inner) {
            return Some(format!(
                "{} is a Git repository of its own, so its files can't land. Remove its `.git` folder",
                change.path
            ));
        }
        let strays: Vec<String> = changes
            .iter()
            .filter(|change| !own.iter().any(|claim| claim.covers(&change.path)))
            .map(|change| change.path.clone())
            .collect();
        (!strays.is_empty()).then(|| {
            format!(
                "it changed files that aren't its own: {}. Put them back as they were, or delete them if they are \
                 new. Yours are: {}",
                listed(&strays),
                self.task.files.join(", ")
            )
        })
    }

    /// Runs the check on the result and decides whether what stands there stays.
    async fn prove(&self, commit: Option<String>, files: FileCount) -> Result<Landing, String> {
        let check = match &self.task.check {
            None => None,
            Some(command) => {
                let ran = self.crew.run(command, &self.result, self.stop).await;
                let failed = match ran {
                    _ if self.stop.is_cancelled() => Landing::Stopped,
                    Err(why) => Landing::Trouble(format!("The check `{command}` can't run: {why}")),
                    Ok(ran) => match ran.exit_code {
                        Some(0) => {
                            let check = Check {
                                command: command.clone(),
                                exit_code: 0,
                                summary: None,
                                duration_ms: None,
                            };
                            return self.keep(commit, files, Some(check)).await;
                        }
                        Some(code) if NOT_THERE.contains(&code) => Landing::Trouble(format!(
                            "The check `{command}` can't run here (exit code {code}): {}",
                            ran.output.trim().lines().last().unwrap_or_default()
                        )),
                        Some(_) if !self.is_alone && wants_a_taken_port(&ran.output) => Landing::PortTaken,
                        Some(code) => Landing::Returned {
                            reason: format!(
                                "its check, `{command}`, ended with exit code {code} on the joined result"
                            ),
                            output: ran.output,
                        },
                        None => Landing::Returned {
                            reason: format!("its check, `{command}`, took too long and was stopped"),
                            output: ran.output,
                        },
                    },
                };
                let is_returned = matches!(failed, Landing::Returned { .. });
                let copy = (is_returned && self.task.writes()).then(|| self.copy.clone());
                on_disk(self.home, move |home| {
                    // The worker has to see what its check saw, or it can't find the cause.
                    if let Some(copy) = copy {
                        home.renew(&copy, commit.as_deref())?;
                    }
                    home.undo()
                })
                .await?;
                return Ok(failed);
            }
        };
        self.keep(commit, files, check).await
    }

    async fn keep(
        &self,
        commit: Option<String>,
        files: FileCount,
        check: Option<Check>,
    ) -> Result<Landing, String> {
        let landed = commit.clone();
        on_disk(self.home, move |home| match landed {
            Some(landed) => home.keep(&landed),
            None => home.undo(),
        })
        .await?;
        Ok(Landing::Landed { commit, files, check, steers: Vec::new() })
    }
}

#[cfg(test)]
#[test]
fn a_taken_port_is_told_from_other_failures() {
    for says in [
        "OSError: [Errno 48] Address already in use",
        "Error: listen EADDRINUSE: address already in use :::3000",
        "x\nError: That port is already in use.",
        "Port 5173 is already in use",
    ] {
        assert!(wants_a_taken_port(says), "{says}");
    }
    for says in
        ["", "error: the name `port` is defined twice", "the name a is already in use", "port 1 is closed"]
    {
        assert!(!wants_a_taken_port(says), "{says}");
    }
}

fn lost_tests(home: &Home, changes: &[Change]) -> Result<Option<String>, String> {
    let ids: Vec<&str> = changes
        .iter()
        .flat_map(|change| [&change.old, &change.new])
        .flatten()
        .map(|entry| entry.id.as_str())
        .collect();
    let mut contents = home.contents(&ids)?.into_iter().map(|content| {
        // A file that isn't text has no tests in it, and still counts as a file that is there.
        String::from_utf8(content).ok().filter(|text| text.len() <= LARGEST_TEST).unwrap_or_default()
    });
    let texts: Vec<(Option<String>, Option<String>)> = changes
        .iter()
        .map(|change| {
            let old = change.old.as_ref().and_then(|_| contents.next());
            let new = change.new.as_ref().and_then(|_| contents.next());
            (old, new)
        })
        .collect();
    let edited: Vec<Edited<'_>> = changes
        .iter()
        .zip(&texts)
        .map(|(change, (old, new))| (change.path.as_str(), old.as_deref(), new.as_deref()))
        .collect();
    Ok(tests_gone(&edited))
}

pub(crate) fn listed(names: &[String]) -> String {
    let more = names.len().saturating_sub(NAMED);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    format!("{}{more}", names[..names.len().min(NAMED)].join(", "))
}
