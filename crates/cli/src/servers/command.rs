//! `blinkcode mcp`

use std::{ffi::OsString, path::PathBuf, sync::Arc};

use blinkcode_config::{Config, Options, Paths};
use blinkcode_mcp::{Added, Error, Kept, Keys, NewServer, Scope, Settings};
use blinkcode_protocol::PermissionMode;
use clap::ValueEnum;

use super::{ServerFiles, import, keys, show, sign_in};
use crate::{
    account::{self, Failure},
    exit::Exit,
    headless::args::{RunArgs, permission_mode},
    out,
    session::serve,
};

#[derive(clap::Args)]
pub struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Add a server: `mcp add files -- npx server-files .` or `mcp add docs https://example.com/mcp`
    Add {
        #[command(flatten)]
        place: Place,
        /// Transport (stdio, http or sse). Blink Code usually detects it automatically.
        #[arg(short, long, value_name = "KIND")]
        transport: Option<String>,
        /// Use `${NAME}` to read a server variable from your environment at startup. Blink Code saves keys it detects
        /// in private settings to the system keychain or, if unavailable, a file only you can read.
        #[arg(short, long, value_name = "NAME=VALUE")]
        env: Vec<String>,
        /// Set an HTTP header, such as `Authorization: Bearer ${TOKEN}`
        #[arg(short = 'H', long, value_name = "NAME: VALUE")]
        header: Vec<String>,
        /// Your company's client ID for servers without automatic registration
        #[arg(long, value_name = "ID")]
        client_id: Option<String>,
        /// Callback port specified in the client registration
        #[arg(long, value_name = "PORT")]
        callback_port: Option<u16>,
        /// Server name. Its tools use the format `mcp__name__tool`.
        name: String,
        /// Server URL or command without arguments
        #[arg(required_unless_present = "command", value_name = "ADDRESS|COMMAND")]
        target: Vec<String>,
        /// Server command and arguments
        #[arg(last = true, conflicts_with = "target")]
        command: Vec<String>,
    },
    /// Add a server from JSON in the form of `.mcp.json`
    AddJson {
        #[command(flatten)]
        place: Place,
        name: String,
        /// Such as `{"command": "npx", "args": ["server-files", "."]}`
        json: String,
    },
    /// List servers and check each connection
    List {
        /// For scripts: one JSON array
        #[arg(long)]
        json: bool,
    },
    /// Show a server's tools, status and errors
    Get {
        name: String,
        /// For scripts: one JSON object
        #[arg(long)]
        json: bool,
    },
    /// Remove a server with its saved sign-in and key
    Remove {
        name: String,
        /// Choose which settings to edit if the server appears in multiple places
        #[arg(short, long, value_enum)]
        scope: Option<Where>,
    },
    /// Sign in to a server with your browser
    Login {
        name: String,
        /// Print the sign-in URL without opening a browser
        #[arg(long)]
        no_browser: bool,
    },
    /// Remove the saved sign-in for a server
    Logout { name: String },
    /// Import servers from Claude Code, Claude Desktop, Codex, Cursor and other tools
    Import {
        /// Import only these servers. Omit names to import all available servers.
        names: Vec<String>,
        /// Import without confirmation
        #[arg(short, long)]
        yes: bool,
    },
    /// Serve file and web tools over stdin and stdout
    Serve {
        /// Choose ask-first, accept-edits, plan or full-access independently of your settings.
        /// The server rejects actions that require approval.
        #[arg(long, value_parser = permission_mode, value_name = "MODE")]
        permission_mode: Option<PermissionMode>,
        /// Allow reading and editing additional folders
        #[arg(long, num_args = 1.., value_name = "FOLDER")]
        add_dir: Vec<PathBuf>,
        /// The only tools to offer, separated by commas
        #[arg(long, value_name = "NAMES")]
        tools: Option<String>,
    },
    /// Stop trusting this project
    Reset,
}

#[derive(clap::Args)]
struct Place {
    /// Choose who can use the server: just you here (local), everyone in this project (project) or just you across projects (user)
    #[arg(short, long, value_enum, default_value_t = Where::Local)]
    scope: Where,
    /// Keep its key in a file only you can read, for a computer whose keychain can't be used
    #[arg(long, alias = "in-file")]
    save_in_file: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Where {
    Local,
    Project,
    User,
}

impl From<Where> for Scope {
    fn from(place: Where) -> Self {
        match place {
            Where::Local => Self::Local,
            Where::Project => Self::Project,
            Where::User => Self::User,
        }
    }
}

/// `mcp add files npx -y server` as many servers print it, with the `--` that says where the command
/// begins.
pub fn with_dashes(mut words: Vec<OsString>) -> Vec<OsString> {
    /// Ours, each with a value.
    const OPTIONS: [&str; 12] = [
        "-C",
        "--cd",
        "-s",
        "--scope",
        "-t",
        "--transport",
        "-e",
        "--env",
        "-H",
        "--header",
        "--client-id",
        "--callback-port",
    ];
    let text = |word: &OsString| word.to_string_lossy().into_owned();
    let is_add = words.len() > 3 && words[1] == "mcp" && words[2] == "add";
    if !is_add || words.iter().any(|word| word == "--") {
        return words;
    }
    let mut at = 3;
    let mut has_name = false;
    while let Some(word) = words.get(at).map(text) {
        if OPTIONS.contains(&&*word) {
            at += 2;
        } else if word.starts_with('-') {
            at += 1;
        } else if !has_name {
            has_name = true;
            at += 1;
        } else {
            let first_option = words[at..].iter().map(text).find(|word| word.starts_with('-'));
            let is_ours = |option: &String| {
                let name = option.split('=').next().unwrap_or_default();
                OPTIONS.contains(&name) || ["-h", "--help", "--save-in-file", "--in-file"].contains(&name)
            };
            if !word.contains("://") && first_option.is_some_and(|option| !is_ours(&option)) {
                words.insert(at, "--".into());
            }
            break;
        }
    }
    words
}

fn find() -> Result<Config, Failure> {
    Ok(Config::load(Options::new(Paths::from_env()?, std::env::current_dir()?))?)
}

/// Wrong words on the command line end like any other wrong use of the program.
fn refused(error: Error) -> Failure {
    let exit = match error {
        Error::Invalid(_) | Error::UnknownServer { .. } => Exit::Usage,
        Error::NeedsSignIn { .. } => Exit::SignIn,
        _ => Exit::Failed,
    };
    Failure::new(error.to_string(), exit)
}

pub fn run(arguments: Arguments) -> Exit {
    account::run_with(find, |config| async move {
        let config = keys::put_away(config, |line| out::note(&line)).await;
        let keys = keys::keys(&config);
        let files = ServerFiles::new(config);
        match arguments.command {
            Command::Add {
                place,
                transport,
                env,
                header,
                client_id,
                callback_port,
                name,
                mut target,
                command,
            } => {
                let headers = header;
                target.extend(command);
                let server = NewServer { transport, target, env, headers, client_id, callback_port };
                let keys = keys_for(&place, &files, keys);
                let added = blinkcode_mcp::add(&*files, &keys, place.scope.into(), &name, &server).await;
                let added = added.map_err(not_added)?;
                say_added(&name, &added, place.save_in_file);
                // Where its command begins was a guess, so a wrong one is seen at once.
                let is_guess = !std::env::args_os().any(|word| word == "--");
                if let Some(runs) = added.runs.filter(|_| is_guess) {
                    out::line(&format!("Runs: {runs}"));
                }
                say_how_to_try(&name);
                Ok(Exit::Done)
            }
            Command::AddJson { place, name, json } => {
                let entry = serde_json::from_str(&json)
                    .map_err(|error| Failure::new(format!("Invalid JSON: {error}"), Exit::Usage))?;
                let keys = keys_for(&place, &files, keys);
                let added = blinkcode_mcp::add_json(&*files, &keys, place.scope.into(), &name, &entry).await;
                say_added(&name, &added.map_err(not_added)?, place.save_in_file);
                say_how_to_try(&name);
                Ok(Exit::Done)
            }
            Command::List { json } => show::list(&files, json).await,
            Command::Get { name, json } => show::one(&files, &name, json).await.map_err(refused),
            Command::Remove { name, scope } => {
                // First, because afterwards nobody knows its address. No sign-in is no problem.
                sign_out(&files, &name).await.ok();
                let scope = scope.map(Scope::from);
                let waiting = match scope {
                    None => files.waiting().into_iter().find(|held| held.name == name),
                    Some(_) => files
                        .held(&name)
                        .into_iter()
                        .find(|held| Some(super::scope(held.origin.level)) == scope),
                };
                let file = match waiting {
                    // Nobody has to say yes to a server to get rid of it.
                    Some(held) => {
                        let level = held.origin.level;
                        let scope = super::scope(level);
                        let entry = files.places(&name).into_iter().find(|place| place.origin.level == level);
                        let file = files.write_server(scope, &name, None).map_err(refused)?;
                        match entry {
                            Some(entry) => keys.forget(scope, &entry.value).await.map(|()| file),
                            None => Ok(file),
                        }
                    }
                    None => blinkcode_mcp::remove(&*files, &keys, scope, &name).await,
                };
                let file = file.map_err(refused)?;
                out::line(&format!("Removed {name} from {}", file.display()));
                Ok(Exit::Done)
            }
            Command::Login { name, no_browser } => {
                sign_in::run(&files, &name, no_browser).await.map_err(refused)
            }
            Command::Logout { name } => {
                sign_out(&files, &name).await.map_err(refused)?;
                out::line(&format!("Removed the saved sign-in for {name}"));
                Ok(Exit::Done)
            }
            Command::Import { names, yes } => import::run(&files, &keys, &names, yes).await,
            Command::Serve { permission_mode, add_dir, tools } => {
                let args = RunArgs { permission_mode, add_dir, tools, ..RunArgs::default() };
                let tools = serve::for_others(&args)
                    .map_err(|failure| Failure::new(failure.message, failure.exit))?;
                blinkcode_mcp::serve_stdio(Arc::new(tools)).await.map_err(refused)?;
                Ok(Exit::Done)
            }
            Command::Reset => {
                files.change(|config| config.distrust_project()).map_err(refused)?;
                out::line(
                    "This project is no longer trusted. Its settings, commands, skills, agents, hooks and servers are off until you trust it again.",
                );
                Ok(Exit::Done)
            }
        }
    })
}

async fn sign_out(files: &ServerFiles, name: &str) -> Result<(), Error> {
    let servers = super::start(&files.only(name)?);
    let done = servers.sign_out(name).await;
    servers.mcp.shutdown().await;
    done
}

fn keys_for(place: &Place, files: &ServerFiles, keys: Keys) -> Keys {
    if place.save_in_file { keys::in_files(&files.read().config) } else { keys }
}

fn not_added(error: Error) -> Failure {
    let more =
        matches!(error, Error::KeyNotKept(_)).then_some("\nTo keep it in a private file, add --save-in-file");
    let failure = refused(error);
    Failure::new(format!("{}{}", failure.words, more.unwrap_or_default()), failure.exit)
}

fn say_added(name: &str, Added { file, kept, .. }: &Added, in_file: bool) {
    out::line(&format!("Added {name} to {}", file.display()));
    match kept {
        Some(Kept::File(key)) if in_file => out::line(&format!(
            "The key is in {}, which only you can read. The settings hold only a reference to it.",
            key.display()
        )),
        Some(kept) => out::line(&keys::place(kept)),
        None => {}
    }
}

fn say_how_to_try(name: &str) {
    out::note(&format!("Run `blinkcode mcp get {name}` to test the connection"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the documentation of servers prints them for Claude Code and Codex.
    #[test]
    fn a_line_without_dashes_means_the_command() {
        let read = |line: &str| {
            let words = line.split(' ').map(OsString::from).collect();
            let words: Vec<String> =
                with_dashes(words).iter().map(|word| word.to_string_lossy().into()).collect();
            words.join(" ")
        };
        for (line, meant) in [
            ("b mcp add think npx -y server", "b mcp add think -- npx -y server"),
            ("b mcp add --in-file think npx -y server", "b mcp add --in-file think -- npx -y server"),
            (
                "b mcp add --save-in-file think npx -y server",
                "b mcp add --save-in-file think -- npx -y server",
            ),
            ("b mcp add -C /work files npx -y server", "b mcp add -C /work files -- npx -y server"),
            (
                "b mcp add -s user -e A=1 x npx -y @a/b@1 --stdio -e K",
                "b mcp add -s user -e A=1 x -- npx -y @a/b@1 --stdio -e K",
            ),
        ] {
            assert_eq!(read(line), meant);
        }
        for same in [
            "b mcp add think -- npx -y server",
            "b mcp add browser npx server@latest",
            "b mcp add files npx server --env A=1",
            "b mcp add files npx server --scope=user",
            "b mcp add web -t http https://a.example/mcp -H X:1",
            "b mcp add web https://a.example/mcp --web",
            "b mcp add files npx server --in-file",
            "b mcp add",
            "b mcp list --json x y",
            "b -p add npx -y",
        ] {
            assert_eq!(read(same), same);
        }
    }
}
