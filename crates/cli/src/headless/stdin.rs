//! What is given to the program through a pipe.

use std::{
    io::{IsTerminal, Read},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

use crate::out::note;

/// More than this belongs in a file the model can read in parts.
const LARGEST: usize = 10 * 1024 * 1024;
/// A pipe that stays open and silent, as under cron or in a parent program, must not hang us.
const SILENCE: Duration = Duration::from_secs(3);

/// The task: what stands on the command line, what comes through the pipe, or both.
pub fn read_task(argument: Option<&str>) -> Result<String, String> {
    let argument = argument.filter(|text| *text != "-");
    if argument.is_some_and(|text| text.trim().is_empty()) {
        return Err("The task is empty.".into());
    }
    let piped = if std::io::stdin().is_terminal() { None } else { read_pipe(argument.is_some())? };
    join(argument, piped.as_deref())
}

fn join(argument: Option<&str>, piped: Option<&str>) -> Result<String, String> {
    match (argument, piped.filter(|text| !text.trim().is_empty())) {
        (Some(task), None) => Ok(task.to_owned()),
        (None, Some(task)) => Ok(task.to_owned()),
        (Some(task), Some(data)) => Ok(format!("{task}\n\n<stdin>\n{data}\n</stdin>")),
        (None, None) => Err("There is no task. Write it behind -p, or send it through a pipe. If it stands \
                             behind an option that takes several values, put `--` before it."
            .into()),
    }
}

/// `None` when there is a task already and the pipe says nothing.
pub fn read_pipe(has_task: bool) -> Result<Option<String>, String> {
    let (pieces, received) = mpsc::channel();
    // It may wait for ever on a silent pipe. It holds nothing, and ends with the program.
    thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = input.read(&mut buffer) {
            if pieces.send(buffer[..count].to_vec()).is_err() {
                return;
            }
        }
    });
    let mut bytes = Vec::new();
    match received.recv_timeout(SILENCE) {
        Ok(piece) => bytes = piece,
        Err(RecvTimeoutError::Disconnected) => return Ok(None),
        Err(RecvTimeoutError::Timeout) if has_task => {
            note(
                "Nothing came through stdin in 3 seconds, so it is left out. Use < /dev/null to skip this wait.",
            );
            return Ok(None);
        }
        Err(RecvTimeoutError::Timeout) => note("Waiting for the task on stdin."),
    }
    for piece in received {
        bytes.extend(piece);
        if bytes.len() > LARGEST {
            return Err(
                "More than 10 MB came through stdin. Save it as a file and name the file in the task.".into(),
            );
        }
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-311
    #[test]
    fn the_task_and_the_pipe_both_arrive() {
        assert_eq!(join(Some("why?"), None).unwrap(), "why?");
        assert_eq!(join(None, Some("do it\n")).unwrap(), "do it\n");
        assert_eq!(join(Some("why?"), Some("log")).unwrap(), "why?\n\n<stdin>\nlog\n</stdin>");
        assert_eq!(join(Some("why?"), Some(" \n")).unwrap(), "why?");
        assert!(join(None, None).is_err() && join(None, Some("\n")).is_err());
    }
}
