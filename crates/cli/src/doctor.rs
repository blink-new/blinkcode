//! `blinkcode doctor`: looks at everything the program needs and says what is wrong and where.
//! It changes nothing, and goes on after each failure: the broken part may be what somebody
//! runs it for.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_account::{Account, AccountError, Environment, Hosts, NoKey};
use blinkcode_config::{Config, Instructions, Options, Paths, Severity};
use blinkcode_net::{Net, Settings};
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::Masker;
use blinkcode_tui::ServerState;
use blinkcode_update::{How, Name, Reach, install_method, this_version};
use serde_json::json;

use crate::{
    account::Failure,
    auth, blink_key,
    exit::Exit,
    import,
    interactive::servers::view,
    out, plugin, servers,
    session::{self, company},
    without_blink::{self, Other},
};

/// A proxy that is there answers at once.
const PROXY_TIME: Duration = Duration::from_secs(5);

#[derive(clap::Args)]
pub struct Arguments {
    /// For scripts: one JSON object
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Good,
    /// It works, and is worth knowing.
    Note,
    Problem,
}

struct Finding {
    part: &'static str,
    state: State,
    says: String,
}

/// What was looked at, in the order a person reads it.
#[derive(Default)]
struct Findings(Vec<Finding>);

impl Findings {
    fn add(&mut self, part: &'static str, state: State, says: impl Into<String>) {
        self.0.push(Finding { part, state, says: says.into() });
    }

    fn has_problem(&self) -> bool {
        self.0.iter().any(|finding| finding.state == State::Problem)
    }
}

pub fn run(arguments: &Arguments) -> Exit {
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("Could not start: {error}"));
            return Exit::Failed;
        }
    };
    let findings = runtime.block_on(look());
    // A name server that hangs must not hold up the end.
    runtime.shutdown_background();
    // The findings hold no key by themselves. A message from outside could.
    let masker = Masker::default();
    if arguments.json {
        let state = |state| match state {
            State::Good => "ok",
            State::Note => "note",
            State::Problem => "problem",
        };
        let list = findings.0.iter().map(
            |one| json!({"part": one.part, "state": state(one.state), "message": masker.mask(&one.says)}),
        );
        let all = json!({"version": this_version().to_string(), "ok": !findings.has_problem(), "findings": list.collect::<Vec<_>>()});
        out::line(&all.to_string());
    } else {
        for Finding { part, state, says } in &findings.0 {
            let state = match state {
                State::Good => "ok",
                State::Note => "note",
                State::Problem => "PROBLEM",
            };
            let says = masker.mask(says).replace('\n', "\n                    ");
            out::advice(&format!("{state:<8} {part:<10} {says}"));
        }
    }
    if findings.has_problem() { Exit::Failed } else { Exit::Done }
}

/// What can be said without asking anybody outside this computer. For a report.
pub fn here() -> Vec<String> {
    let mut found = Findings::default();
    look_here(&mut found);
    helpers(&mut found);
    found.0.into_iter().map(|one| format!("{}: {}", one.part, one.says)).collect()
}

fn look_here(found: &mut Findings) -> Option<Config> {
    program(found);
    match Paths::from_env() {
        Ok(paths) => settings(found, paths),
        Err(error) => {
            found.add("settings", State::Problem, error.to_string());
            None
        }
    }
}

async fn look() -> Findings {
    let mut found = Findings::default();
    let environment = Environment::of_this_process();
    let config = look_here(&mut found);
    let net = Net::new(Settings::from_env());
    proxy(&mut found, &environment, &net).await;
    let account = async {
        match Hosts::from_environment(&environment) {
            Ok(hosts) => sign_in(&mut found, &environment, config.as_ref(), &Account::new(net, hosts)).await,
            Err(error) => found.add("network", State::Problem, error.to_string()),
        }
    };
    let ((), servers) = tokio::join!(account, of_servers(config.as_ref()));
    for (state, says) in servers {
        found.add("servers", state, says);
    }
    helpers(&mut found);
    found
}

/// Each server is started and ended again, as a session would do it. Only then is it known what is wrong.
async fn of_servers(config: Option<&Config>) -> Vec<(State, String)> {
    let Some(config) = config else { return Vec::new() };
    let root = config.project().root.clone();
    let found = servers::show::tried_for_a_person(&servers::ServerFiles::new(config.clone())).await;
    let found: Vec<_> = found.into_iter().map(|server| view(server, &root)).collect();
    let count = (!found.is_empty()).then(|| (State::Good, blinkcode_tui::servers_counted(&found)));
    let reasons = found.iter().filter_map(|server| {
        let why = match &server.state {
            // Here nobody can type `/mcp`.
            ServerState::NeedsSignIn => format!("needs a sign-in · blinkcode mcp login {}", server.name),
            ServerState::Starting => "no answer in 10 s".to_owned(),
            _ => server.trouble()?,
        };
        Some((State::Note, format!("{}: {why}", server.name)))
    });
    count.into_iter().chain(reasons).collect()
}

fn program(found: &mut Findings) {
    let version = this_version();
    let Ok(program) = std::env::current_exe() else {
        return found.add(
            "program",
            State::Note,
            format!("{version}, and the system doesn't say where it is"),
        );
    };
    let program = program.canonicalize().unwrap_or(program);
    let by = match install_method(&program) {
        How::Ours => String::new(),
        other => other.removal().map(|(name, _)| format!(", installed with {name}")).unwrap_or_default(),
    };
    found.add("program", State::Good, format!("{version} at {}{by}", plain(&program)));
    let name = if cfg!(windows) { "blinkcode.exe" } else { "blinkcode" };
    if let Some(first) = in_path(name).and_then(|first| first.canonicalize().ok())
        && first != program
        && !(matches!(install_method(&program), How::Package(..)) && is_our_starter(&first, &program))
    {
        let says =
            format!("Typing `blinkcode` starts another copy: {}. It comes first in PATH.", plain(&first));
        found.add("program", State::Note, says);
    }
    if blinkcode_sandbox::shows_own_variables() {
        let says = "On this Mac Blink Code can't hide the variables it was started with, so commands can read keys \
                    that your shell exports. System Integrity Protection may be off.";
        found.add("program", State::Note, says);
    }
    for (parent, keys) in blinkcode_sandbox::parents_that_show_keys() {
        let what_helps = if matches!(&*parent, "node" | "bun") {
            "Installed with `npm install -g` and Node.js 22.15 or newer, Blink Code takes its place"
        } else {
            "Don't export keys in the start file of your shell"
        };
        let says = format!(
            "{parent}, which Blink Code was started from, shows {} to every command. {what_helps}.",
            keys.join(", ")
        );
        found.add("program", State::Note, says);
    }
    if let How::Package(manager, reach, _) = install_method(&program)
        && reach != Reach::Once
        && has_both_packages(&program)
    {
        let command = How::Package(manager, reach, Name::Scoped).removal();
        let says = format!(
            "Two packages bring the command `blinkcode`, and hold the same. Remove the longer one: {}",
            command.map(|(_, command)| command).unwrap_or_default()
        );
        found.add("program", State::Note, says);
    }
}

/// Side by side in one `node_modules`, where they take the command from each other.
fn has_both_packages(program: &Path) -> bool {
    let parts: Vec<_> = program.iter().collect();
    let Some(at) = parts.iter().position(|part| *part == "node_modules") else { return false };
    let modules: PathBuf = parts[..=at].iter().collect();
    [Name::Plain, Name::Scoped].iter().all(|name| modules.join(name.on_npm()).join("package.json").exists())
}

/// With the package from npm, a small file starts the program: ours, or one that the package manager
/// has written, which names ours. Bun's on Windows is a program that names nobody, in `bin` beside the
/// `install/global` that holds us.
fn is_our_starter(file: &Path, program: &Path) -> bool {
    let named = |text: &str, ours: &str| text.replace('\\', "/").contains(ours);
    let of_bun = |bun: &Path| program.starts_with(bun.join("install").join("global"));
    let place = file.to_string_lossy();
    // Both packages have the starter in the same place, `@blinkdotnew/blinkcode` in a folder more.
    named(&place, "node_modules/blinkcode/")
        || named(&place, "@blinkdotnew/blinkcode/")
        || file.ancestors().nth(2).is_some_and(of_bun)
        || (file.metadata().is_ok_and(|about| about.len() < 16 * 1024)
            && std::fs::read_to_string(file).is_ok_and(|text| named(&text, "blinkcode/bin/blinkcode")))
}

/// A path as people know it: Windows gives the real one as `\\?\C:\…`.
fn plain(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(short) if short.as_bytes().get(1) == Some(&b':') => short.to_owned(),
        _ => text,
    }
}

/// `None` when a company's rules can't be followed; then the program doesn't start either.
fn settings(found: &mut Findings, paths: Paths) -> Option<Config> {
    for (what, folder) in [("settings", &paths.config), ("sessions", &paths.data)] {
        let there = folder.ancestors().find(|part| part.exists());
        let says = format!("{what} are in {}", folder.display());
        if there.is_some_and(|folder| !may_write(folder)) {
            found.add(
                "folders",
                State::Problem,
                format!(
                    "Can't write to the {what} folder at {}. Check your write permissions.",
                    folder.display()
                ),
            );
        } else {
            found.add("folders", State::Good, says);
        }
    }
    let here = std::env::current_dir().unwrap_or_default();
    let config = match Config::load(Options::new(paths, here)) {
        Ok(config) => config,
        Err(error) => {
            found.add("settings", State::Problem, error.to_string());
            return None;
        }
    };
    for problem in config.problems() {
        let state = if problem.severity == Severity::Hint { State::Note } else { State::Problem };
        found.add("settings", state, format!("{}: {}", problem.origin, problem.message));
    }
    let rules = RuleSet::from_config(&config);
    for problem in rules.problems() {
        // Nobody has to change a rule for a tool that only Claude Code has.
        let is_note = problem.severity == Severity::Hint
            || problem.severity == Severity::Once && problem.no_tool.is_some();
        let state = if is_note { State::Note } else { State::Problem };
        found.add("settings", state, format!("{}: {}", problem.origin, problem.message));
    }
    if config.problems().is_empty() && rules.problems().is_empty() {
        found.add("settings", State::Good, "All settings files are readable");
    }
    let is_open = !sandbox(found, &config);
    for (_, what, does) in
        [(rules.refuses_files(), "files", "opens"), (rules.refuses_hosts(), "hosts", "connects to")]
            .into_iter()
            .filter(|(refuses, ..)| is_open && *refuses)
    {
        let says = format!(
            "Your rules refuse {what}. Without the sandbox that holds for the agent's own tools and for what a command \
             names, and not for what a program or a script {does} by itself"
        );
        found.add("sandbox", State::Note, says);
    }
    extensions(found, &config);
    for rules in config.company_rules() {
        found.add("company", State::Note, format!("{}: {}", rules.source, rules.says.join("; ")));
    }
    if let Err(refused) = company::may_start(&config) {
        found.add("company", State::Problem, refused);
    }
    for text in company::not_applied(&config) {
        found.add("settings", State::Problem, text);
    }
    if !config.spending_limits().is_empty() {
        found.add("spending", State::Good, session::spent_in_words(&config));
    }
    for open in servers::keys::open(&config) {
        let says = format!(
            "The key for MCP server {} is stored in plain text in {}, where every command can read it. \
             Store it in an environment variable and use `${{NAME}}`.",
            open.server,
            open.file.display()
        );
        found.add("settings", State::Note, says);
    }
    for entry in &config.settings().sandbox.excluded_commands {
        if let Some(says) = is_alone(entry) {
            found.add("settings", State::Note, says);
        }
    }
    let elsewhere = [
        import::found(&config),
        servers::elsewhere(&config).map(|offer| offer.in_words()),
        plugin::missing(&config),
    ];
    for says in elsewhere.into_iter().flatten() {
        found.add("settings", State::Note, says);
    }
    if !config.held_back().is_empty() {
        let names: Vec<_> =
            config.held_back().iter().map(|held| format!("{} {}", held.kind, held.name)).collect();
        let says =
            format!("This folder isn't trusted. Run /trust to review what's disabled: {}.", names.join(", "));
        found.add("trust", State::Note, says);
    }
    Some(config)
}

/// `docker` in `sandbox.excludedCommands` once meant `docker ps` as well.
fn is_alone(entry: &str) -> Option<String> {
    let entry = entry.trim();
    let that = if entry.contains(char::is_whitespace) { "that line" } else { "that word" };
    (!entry.is_empty() && !entry.contains('*')).then(|| {
        format!(
            "`sandbox.excludedCommands`: `{entry}` is only {that} alone. For all of its commands write `{entry} *`."
        )
    })
}

/// Whether the sandbox holds commands here, tried out.
fn sandbox(found: &mut Findings, config: &Config) -> bool {
    let set = &config.settings().sandbox;
    let is_held = set.required || set.allow_unconfined == Some(false);
    if set.enabled == Some(false) && !is_held {
        let why = config.explain("sandbox.enabled").into_iter().next();
        let place = why.map(|one| format!(" in {}", one.origin)).unwrap_or_default();
        let says = format!(
            "The sandbox is off, because `sandbox.enabled` is false{place}. Commands ask for approval"
        );
        found.add("sandbox", State::Note, says);
        return false;
    }
    let why = blinkcode_sandbox::SandboxRunner::new().why_unconfined().map(str::to_owned);
    let holds = why.is_none();
    match why {
        None => found.add("sandbox", State::Good, "Commands run in the sandbox"),
        // Nothing here can be repaired.
        Some(why) if cfg!(windows) => found.add("sandbox", State::Note, why),
        Some(why) => found.add("sandbox", State::Problem, why),
    }
    for says in session::kept_closed(config) {
        found.add("sandbox", State::Note, says);
    }
    holds
}

/// Skills, agents, commands and instruction files. The program works without the ones that are left
/// out, so none of it is a problem of its own.
fn extensions(found: &mut Findings, config: &Config) {
    let all = config.find_extensions(&[]);
    let (hints, wrong): (Vec<_>, Vec<_>) =
        all.problems().iter().partition(|problem| problem.severity == Severity::Hint);
    for problem in wrong {
        found.add("skills", State::Note, format!("{}: {}", problem.origin, problem.message));
    }
    // Skills are made for many programs, and most have keys of the others.
    if let Some(first) = hints.first() {
        let more =
            if hints.len() > 1 { format!(" And {} more like it.", hints.len() - 1) } else { String::new() };
        let says = format!("{}: {}{more}", first.origin, first.message);
        found.add("skills", State::Note, says);
    }
    let instructions = Instructions::load(config, &session::refuses(config));
    for problem in instructions.problems() {
        found.add("files", State::Note, problem);
    }
}

/// Asks the system, because a folder made with `sudo` looks like any other.
#[cfg(unix)]
fn may_write(folder: &Path) -> bool {
    rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_ok()
}

#[cfg(windows)]
fn may_write(folder: &Path) -> bool {
    folder.metadata().is_ok_and(|about| !about.permissions().readonly())
}

/// Each variable that sets a proxy, by its own name, because that is where it is repaired.
async fn proxy(found: &mut Findings, environment: &Environment, net: &Net) {
    // The first one that is set counts, as in `blinkcode_net::Settings`.
    let first = |names: [&'static str; 4]| names.into_iter().find(|name| environment.get(name).is_some());
    let mut names = Vec::new();
    names.extend(first(["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]));
    names.extend(first(["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"]));
    names.dedup();
    // This builds the client with every proxy and certificate, and sends nothing.
    if let Err(error) = net.client("https://blink.new/").await {
        let place = if names.is_empty() { String::new() } else { format!(" Set by {}.", names.join(", ")) };
        return found.add("network", State::Problem, format!("{error}{place}"));
    }
    for name in names {
        let Some(address) = environment.get(name).and_then(proxy_address) else { continue };
        let connect = tokio::net::TcpStream::connect(address.clone());
        match tokio::time::timeout(PROXY_TIME, connect).await {
            Ok(Ok(_)) => {
                found.add("network", State::Good, format!("The proxy set by {name} responded at {address}"))
            }
            Ok(Err(error)) => {
                let says = format!("Can't reach the proxy set by {name} at {address}: {error}");
                found.add("network", State::Problem, says);
            }
            Err(_) => {
                found.add(
                    "network",
                    State::Problem,
                    format!("The proxy set by {name} didn't respond at {address}"),
                );
            }
        }
    }
}

/// `host:port` without a name or password.
fn proxy_address(text: &str) -> Option<String> {
    let text = if text.contains("://") { text.to_owned() } else { format!("http://{text}") };
    let address = url::Url::parse(&text).ok()?;
    let usual = if address.scheme().starts_with("socks") { 1080 } else { 80 };
    Some(format!("{}:{}", address.host_str()?, address.port_or_known_default().unwrap_or(usual)))
}

async fn sign_in(
    found: &mut Findings,
    environment: &Environment,
    config: Option<&Config>,
    account: &Account,
) {
    // Without settings it was said already what is wrong with them.
    let Some(config) = config else { return };
    let chosen = match blink_key::key(config, None).await {
        Ok(chosen) => chosen,
        Err(error) => {
            if matches!(error, NoKey::SignedOut)
                && let Some(other) = without_blink::find(config, environment).await
            {
                return other_provider(found, other).await;
            }
            return found.add("sign-in", State::Problem, error.to_string());
        }
    };
    found.add("sign-in", State::Good, format!("{} {}", chosen.explain(), chosen.key));
    match account.named_standing(&chosen.key).await {
        Ok(standing) => {
            let host = account.hosts().ai("/");
            let host = host.host_str().unwrap_or_default();
            found.add("network", State::Good, format!("{host} responded"));
            let workspace =
                standing.workspace.as_ref().map(|one| format!("{}, ", one.name)).unwrap_or_default();
            let plan = standing.key.plan.as_deref().unwrap_or("unknown");
            found.add("account", State::Good, format!("{workspace}plan {plan}"));
            if let Some(step) = standing.next_step(account.hosts()) {
                found.add("account", State::Problem, step.to_string());
            } else if let Some(advice) = standing.advice(account.hosts()) {
                found.add("account", State::Note, advice);
            }
        }
        Err(error) => {
            let part = if matches!(error, AccountError::Refused(_)) { "account" } else { "network" };
            let step = auth::helps(&error, account.hosts(), &chosen);
            found.add(part, State::Problem, format!("{error}\n{step}"));
        }
    }
}

/// Nobody is signed in to Blink, and nobody has to be.
async fn other_provider(found: &mut Findings, other: Result<Other, Failure>) {
    let other = match other {
        Ok(other) => other,
        Err(failure) => return found.add("sign-in", State::Problem, failure.words),
    };
    found.add("sign-in", State::Good, other.explain());
    match other.check().await {
        Ok(()) if other.key().is_none() => {}
        Ok(()) => found.add("network", State::Good, format!("{} accepts your key", other.title())),
        Err(problem) => {
            let part = if problem.is_refused { "account" } else { "network" };
            found.add(part, State::Problem, problem.words);
        }
    }
}

/// Programs that are not part of ours and make it better. Nothing is started.
fn helpers(found: &mut Findings) {
    match in_path(if cfg!(windows) { "git.exe" } else { "git" }) {
        Some(git) => found.add("helpers", State::Good, format!("git at {}", git.display())),
        None => found.add(
            "helpers",
            State::Note,
            "Git isn't on your PATH. Undo still works, but the model won't see your branch or changes.",
        ),
    }
}

fn in_path(name: impl AsRef<OsStr>) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let name = Path::new(name.as_ref());
    std::env::split_paths(&path).map(|folder| folder.join(name)).find(|file| file.is_file())
}
