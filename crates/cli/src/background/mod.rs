//! `--background`: a session that goes on when the terminal is closed.
//!
//! Each has a process of its own ([`keeper`]) and a socket in our data folder, which no command in
//! the sandbox can reach. Whoever asks for it with `--resume` is connected ([`join`]) as long as it
//! runs, and opens its file afterwards. There is no service that always runs.

mod keeper;
mod limit;
mod tell;

use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_background::{Connection, Neighbor, ask, detach};
use blinkcode_store::{SessionId, Store};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::task::JoinSet;

use crate::{
    exit::Exit,
    headless::{self, args::RunArgs, stdin},
    out,
    session::{Failure, Handed},
};
pub use keeper::keep;
use limit::count;

/// The hidden command with which we start ourselves. Everything else comes through the pipe.
pub const COMMAND: &str = "background-session";
/// What a session may cost when the person said nothing and until it is known who pays. Nobody watches it.
const BUDGET_USD: f64 = 10.0;
/// How long it may work then, without the time in which it waits for the person.
const LONGEST: Duration = Duration::from_secs(8 * 60 * 60);

/// So long a session has to end when somebody stops it. What it runs gets a moment for that, too.
const ENDS: Duration = Duration::from_secs(30);

/// What the new process has to know, as one line in its input. The task isn't among its arguments,
/// where every program on this computer could read it.
#[derive(Serialize, Deserialize)]
struct Orders {
    /// The options of the command line, as they were given.
    options: Vec<String>,
    task: String,
    /// The session, when the person had it on the screen until now.
    handed: Option<Handed>,
}

/// The first and only line of its output.
#[derive(Serialize, Deserialize)]
struct Ready {
    id: String,
    budget_usd: f64,
    /// The person gave that limit.
    is_own: bool,
    /// When credits of a plan pay: how many of them at most, and how many there are.
    credits: Option<(f64, f64)>,
    full_access: bool,
    /// Seconds.
    longest: u64,
    /// Seconds.
    waits: u64,
}

impl Ready {
    /// In what really pays.
    fn limits(&self) -> String {
        let (usd, time) = (self.budget_usd, in_words(self.longest));
        let credits = self.credits.map(|(most, left)| format!("{} of your {}", count(most), count(left)));
        match credits {
            Some(credits) if self.is_own => {
                format!("${usd:.2} ({credits} credits) and {time} of work at most")
            }
            Some(credits) => format!("at most {credits} credits and {time} of work"),
            None => format!("${usd:.2} and {time} of work at most"),
        }
    }
}

/// Starts the session and says how to come back to it. `options` are those of the command line.
pub fn start(run: &RunArgs, options: Vec<OsString>) -> Exit {
    let task = stdin::read_task(run.prompt.as_deref());
    // It names the option behind which a prompt stands.
    let task = task.map_err(|why| Failure::usage(why.replace("after -p", "after --background")));
    match task.and_then(|task| begin(options, task, None)) {
        Ok(ready) => {
            // For a script, the id alone.
            out::line(&ready.id);
            announce(&ready);
            Exit::Done
        }
        Err(failure) => {
            out::error(&failure.message);
            failure.exit
        }
    }
}

/// The same with the session that was on the screen. When that fails it is still the person's here.
pub fn go_on(options: Vec<OsString>, handed: Handed) -> Result<(), Failure> {
    begin(options, String::new(), Some(handed)).map(|ready| announce(&ready))
}

fn announce(ready: &Ready) {
    // Each has a limit of its own, and the person pays for all of them. The new process can't ask: to the others it
    // is the child of a session.
    beside(ready).iter().for_each(|line| out::note(line));
    let question = if ready.full_access {
        "Full access is on, so it asks about almost nothing."
    } else {
        &format!("When it has a question, it waits {} for you.", in_words(ready.waits))
    };
    out::note(&format!(
        "It works in the background, also when you close this terminal, for {}. It ends when it is done. {question}\n\
         To look in, or to go on later: blinkcode --resume {}",
        ready.limits(),
        ready.id
    ));
}

fn in_words(seconds: u64) -> String {
    match seconds {
        0..120 => format!("{seconds} s"),
        120..3_600 => format!("{} min", seconds / 60),
        _ if seconds % 3_600 == 0 => format!("{} h", seconds / 3_600),
        _ => format!("{} h {} min", seconds / 3_600, seconds % 3_600 / 60),
    }
}

fn begin(options: Vec<OsString>, task: String, handed: Option<Handed>) -> Result<Ready, Failure> {
    let options = options.into_iter().map(|option| option.into_string());
    let options: Vec<String> = options
        .collect::<Result<_, _>>()
        .map_err(|option| Failure::usage(format!("This option is no text: {}", option.display())))?;
    let failed = |error: std::io::Error| Failure {
        exit: Exit::Failed,
        message: format!("The session could not be started in the background: {error}"),
    };
    let orders =
        serde_json::to_string(&Orders { options, task, handed }).map_err(|error| failed(error.into()))?;
    let program = std::env::current_exe().map_err(failed)?;
    let mut child =
        detach::start(&program, &[COMMAND.into()], format!("{orders}\n").as_bytes()).map_err(failed)?;
    // What it has to say before it is on its own, such as the name of its worktree.
    let (tell, told) = std::sync::mpsc::channel();
    let mut said = child.stderr.take();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        said.as_mut().map(|said| said.read_to_end(&mut text));
        tell.send(String::from_utf8_lossy(&text).trim().to_owned()).ok();
    });
    let mut line = String::new();
    if let Some(out) = child.stdout.take() {
        BufReader::new(out).read_line(&mut line).map_err(failed)?;
    }
    // It lets go of the pipe right after that line. A program it started could still hold it.
    let said = told.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    match serde_json::from_str(&line) {
        Ok(ready) => {
            if !said.is_empty() {
                out::note(&said);
            }
            Ok(ready)
        }
        // It said why itself.
        Err(_) => {
            let code = child.wait().map_err(failed)?.code();
            let exit = if code == Some(Exit::SignIn as i32) { Exit::SignIn } else { Exit::Usage };
            let is_known = code.is_some_and(|code| code == Exit::SignIn as i32 || code == Exit::Usage as i32);
            Err(Failure { exit: if is_known { exit } else { Exit::Failed }, message: said })
        }
    }
}

/// What the process that started us wants. For [`COMMAND`] only.
pub fn orders() -> Result<(Vec<String>, String, Option<Handed>), Failure> {
    let mut line = String::new();
    let read = std::io::stdin().lock().read_to_string(&mut line);
    let orders = read.ok().and_then(|_| serde_json::from_str::<Orders>(&line).ok());
    let Orders { options, task, handed } =
        orders.ok_or_else(|| Failure::usage("This command is for Blink Code itself. Use --background."))?;
    Ok((options, task, handed))
}

fn say_ready(ready: &Ready) -> std::io::Result<()> {
    let line = serde_json::to_string(ready)?;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}")?;
    out.flush()
}

/// The socket of a session. Its name is short, because the whole path has to fit in 104 bytes.
fn door(data: &Path, id: &str) -> PathBuf {
    let name: String = Sha256::digest(id).iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    data.join("run").join(name)
}

/// Whether it seems to run in the background. A program that was killed leaves its door there.
pub fn may_run(data: &Path, id: &str) -> bool {
    door(data, id).exists()
}

/// Whether anybody answers behind one of the doors.
pub fn any_runs(data: &Path) -> bool {
    let doors = std::fs::read_dir(data.join("run")).into_iter().flatten().flatten();
    doors.into_iter().any(|door| std::os::unix::net::UnixStream::connect(door.path()).is_ok())
}

/// The other sessions at work, and what all of them may still spend together with this one. `None` when there are none.
fn beside(new: &Ready) -> Option<String> {
    let data = blinkcode_config::Paths::from_env().ok()?.data;
    let own = door(&data, &new.id);
    let doors = std::fs::read_dir(data.join("run")).into_iter().flatten().flatten().map(|door| door.path());
    let doors: Vec<PathBuf> = doors.filter(|door| *door != own).collect();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    let others = runtime.block_on(async {
        let asked: JoinSet<Neighbor> =
            doors.into_iter().map(|door| async move { ask(&door).await }).collect();
        asked.join_all().await
    });
    in_short(&others, new.budget_usd)
}

fn in_short(others: &[Neighbor], budget_usd: f64) -> Option<String> {
    let silent = others.iter().filter(|other| **other == Neighbor::Silent).count();
    let limits = others.iter().filter_map(|other| match other {
        Neighbor::Works { may_spend_usd } => Some(*may_spend_usd),
        _ => None,
    });
    let limits: Vec<f64> = limits.collect();
    let (are, they) = match limits.len() + silent {
        0 => return None,
        1 => ("1 other session is".to_owned(), "it"),
        many => (format!("{many} other sessions are"), "they"),
    };
    let sum = budget_usd + limits.iter().sum::<f64>();
    let unknown = match silent {
        0 => String::new(),
        1 => " One of them doesn't say what it may spend, so that comes on top.".to_owned(),
        many => format!(" {many} of them don't say what they may spend, so that comes on top."),
    };
    Some(format!(
        "{are} at work here. Together with this one {they} may spend up to ${sum:.2} more.{unknown}"
    ))
}

/// Whether it does. One that is open and has no door is in a window.
pub fn runs(store: &Store, data: &Path, id: &SessionId) -> bool {
    may_run(data, &id.to_string()) && store.is_open(id)
}

/// Stops it, and comes back when its process has let go of it.
pub fn stop(store: &Store, data: &Path, id: &SessionId) -> Result<(), Failure> {
    let failed = |message: String| Failure { exit: Exit::Failed, message };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    let runtime = runtime.map_err(|error| failed(format!("The program could not start: {error}")))?;
    runtime.block_on(async {
        let Some(connection) = join(data, &id.to_string(), u64::MAX).await? else { return Ok(()) };
        let over = async {
            connection.end().await;
            while store.is_open(id) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let over = tokio::time::timeout(ENDS, over).await;
        over.map_err(|_| failed("It doesn't end. Its process may hang.".into()))
    })
}

/// Waits until the process that had the session has let go of it.
pub async fn is_free(id: &str) -> bool {
    let store = blinkcode_config::Paths::from_env().ok().and_then(|paths| Store::open(paths.data).ok());
    let Some((store, id)) = store.zip(id.parse::<SessionId>().ok()) else { return false };
    let free = async {
        while store.is_open(&id) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(ENDS, free).await.is_ok()
}

/// Connects to the session when it runs in the background. Everything after the event `after`
/// comes. `None` when it doesn't run there.
pub async fn join(data: &Path, id: &str, after: u64) -> Result<Option<Connection>, Failure> {
    match Connection::join(&door(data, id), id, after).await {
        Ok(Some(joined)) => joined.map(Some).map_err(Failure::usage),
        Ok(None) => Ok(None),
        Err(error) => Err(Failure {
            exit: Exit::Failed,
            message: format!("The session runs in the background, and connecting to it failed: {error}"),
        }),
    }
}

/// The limits of a session that nobody watches, unless the person gave some. What it had spent
/// before isn't counted against ours. Says how much is left.
fn set_limits(run: &mut RunArgs, of_settings: Option<f64>, spent: f64) -> (f64, Duration) {
    let budget = run.max_budget_usd.or(of_settings).unwrap_or(spent + BUDGET_USD);
    run.max_budget_usd = Some(budget);
    ((budget - spent).max(0.0), *run.max_time.get_or_insert(LONGEST))
}

/// What the task says, as the session takes it.
fn first_command(run: &RunArgs, task: &str) -> Result<blinkcode_protocol::Command, Failure> {
    let attached = headless::attached(run)?;
    Ok(headless::own_command(task).unwrap_or_else(|| headless::prompt_of(task.to_owned(), attached)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_about_the_others_counts_what_it_knows() {
        let works = |may_spend_usd| Neighbor::Works { may_spend_usd };
        assert_eq!(in_short(&[], 10.0), None);
        // Left behind by one that was killed.
        assert_eq!(in_short(&[Neighbor::Nobody], 10.0), None);
        let line = in_short(&[works(2.0), Neighbor::Silent, works(5.5)], 10.0).unwrap();
        assert_eq!(
            line,
            "3 other sessions are at work here. Together with this one they may spend up to $17.50 more. One of them \
             doesn't say what it may spend, so that comes on top."
        );
    }
}
