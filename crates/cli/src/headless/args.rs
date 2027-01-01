//! The arguments of a run and of a session, without the subcommands of the program.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_protocol::{Effort, PermissionMode};
use clap::{Args, ValueEnum};

/// Printed below the options.
pub const EXIT_CODES: &str = "Exit codes of -p: 0 done, 1 failed, 2 wrong usage, 3 sign-in, 4 payment, 5 turn limit, \
                              6 budget limit, 7 provider not available, 8 refused, 9 answer doesn't fit the \
                              schema, 10 out of time, 11 a review found something, 130 and 143 interrupted, 141 reader gone";

/// Where the person can type a secret, so that nobody sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SecretField {
    /// Nowhere, and they can't start with one either: an editor or another program is between us.
    #[default]
    None,
    /// Plain lines show what is typed. The person is at a terminal and can start with `--secret-env`.
    Shown,
    /// The full screen.
    Hidden,
}

/// What to do and how. The program adds its subcommands beside it.
#[derive(Debug, Clone, Default, Args)]
pub struct RunArgs {
    /// Put the prompt before options that take multiple values or after `--`
    pub prompt: Option<String>,

    /// Run without the interactive screen, print the answer and exit
    #[arg(short = 'p', long)]
    pub print: bool,

    /// Print the answer as text, one final JSON object or one JSON object per event
    #[arg(long, value_enum, default_value_t, value_name = "FORMAT")]
    pub output_format: OutputFormat,

    /// Read text or one JSON command per line
    #[arg(long, value_enum, default_value_t, value_name = "FORMAT")]
    pub input_format: InputFormat,

    /// Stream partial text with stream-json
    #[arg(long)]
    pub include_partial_messages: bool,

    /// Include hook start and finish events with stream-json
    #[arg(long)]
    pub include_hook_events: bool,

    /// Echo each prompt when its turn starts with stream-json input and output
    #[arg(long)]
    pub replay_user_messages: bool,

    /// Send questions as events and wait for answers on stdin. Use stream-json for
    /// both input and output.
    #[arg(long)]
    pub attended: bool,

    /// Require the answer to match a JSON Schema supplied as a file or inline
    #[arg(long, visible_alias = "json-schema", value_name = "FILE|JSON")]
    pub output_schema: Option<String>,

    /// Also save the answer to this file
    #[arg(short = 'o', long, value_name = "FILE")]
    pub output_last_message: Option<PathBuf>,

    /// Continue the most recent session in this folder
    #[arg(short = 'c', long = "continue", conflicts_with = "resume")]
    pub continue_last: bool,

    /// Resume a session by ID, ID prefix or name, or choose one from a list
    #[arg(short = 'r', long, value_name = "SESSION", num_args = 0..=1, default_missing_value = "")]
    pub resume: Option<String>,

    /// Use --continue or --resume on a copy and keep the original session intact
    #[arg(long)]
    pub fork_session: bool,

    /// Set the new session ID
    #[arg(long, value_name = "ID")]
    pub session_id: Option<String>,

    /// Name the new session
    #[arg(short = 'n', long, value_name = "NAME")]
    pub name: Option<String>,

    /// Skip saving the session file
    #[arg(long, visible_alias = "ephemeral", conflicts_with_all = ["continue_last", "resume"])]
    pub no_session_persistence: bool,

    /// Choose a model or use `provider:model` to select a configured provider
    #[arg(long, value_name = "NAME")]
    pub model: Option<String>,

    /// Try these models in order if the first one can't answer
    #[arg(long, value_delimiter = ',', value_name = "NAMES")]
    pub fallback_model: Vec<String>,

    /// Set reasoning effort to off, minimal, low, medium, high, xhigh or max
    #[arg(long, value_parser = effort, value_name = "LEVEL")]
    pub effort: Option<Effort>,

    /// Choose a permission mode: ask-first, accept-edits, plan, auto, allowed-only or full-access
    #[arg(long, value_parser = permission_mode, value_name = "MODE")]
    pub permission_mode: Option<PermissionMode>,

    /// Use --permission-mode full-access. A command that gives a reason leaves the sandbox without asking, and the
    /// project's hooks and scripts that it starts run outside with it
    #[arg(long, conflicts_with = "permission_mode")]
    pub dangerously_skip_permissions: bool,

    /// Allow matching actions without asking, such as "Bash(git log *)" Read
    #[arg(long, visible_alias = "allowedTools", num_args = 1.., value_name = "RULE")]
    pub allowed_tools: Vec<String>,

    /// Block matching actions. Use a tool name alone to disable it.
    #[arg(long, visible_alias = "disallowedTools", num_args = 1.., value_name = "RULE")]
    pub disallowed_tools: Vec<String>,

    /// Offer only these built-in tools, separated by commas. Leave empty for none.
    #[arg(long, value_name = "NAMES")]
    pub tools: Option<String>,

    /// Disable features for this run (web-search, agents, notes)
    #[arg(long, value_enum, value_delimiter = ',', value_name = "NAMES")]
    pub without: Vec<Extra>,

    /// Use only built-in tools, skipping your own and project hooks, skills, agents,
    /// instructions, notes and MCP servers. Settings, sign-in and company rules still apply.
    #[arg(long, visible_alias = "safe")]
    pub bare: bool,

    /// Allow reading and editing additional folders
    #[arg(long, num_args = 1.., value_name = "FOLDER")]
    pub add_dir: Vec<PathBuf>,

    /// Limit model calls per prompt
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..), value_name = "N")]
    pub max_turns: Option<u32>,

    /// Stop this run before it costs more than this, including subagents
    ///
    /// No answer may be longer than the rest of the money pays for. Two things nobody can promise: what is read is
    /// estimated until the provider has counted it, and a provider can ignore the longest answer it was given.
    #[arg(long, value_parser = dollars, value_name = "DOLLARS")]
    pub max_budget_usd: Option<f64>,

    /// Stop this run after this many tokens, input and output together
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..), value_name = "N")]
    pub max_tokens: Option<u64>,

    /// Stop after a duration such as 90s, 30m or 2h
    #[arg(long, value_parser = duration, value_name = "TIME")]
    pub max_time: Option<Duration>,

    /// Replace the default instructions with this text
    #[arg(long, value_name = "TEXT")]
    pub system_prompt: Option<String>,

    /// Replace the default instructions with the contents of a file
    #[arg(long, value_name = "FILE", conflicts_with = "system_prompt")]
    pub system_prompt_file: Option<PathBuf>,

    /// Append this text to the instructions
    #[arg(long, value_name = "TEXT")]
    pub append_system_prompt: Option<String>,

    /// Append instructions from a file before any additional text
    #[arg(long, value_name = "FILE")]
    pub append_system_prompt_file: Option<PathBuf>,

    /// Add this text to the instructions of every agent, and not to those of the main one
    #[arg(long, visible_alias = "append-subagent-system-prompt", value_name = "TEXT")]
    pub append_agent_prompt: Option<String>,

    /// The same, from a file. Its text comes first
    #[arg(long, visible_alias = "append-subagent-system-prompt-file", value_name = "FILE")]
    pub append_agent_prompt_file: Option<PathBuf>,

    /// Load additional settings from a file or inline JSON for this run
    #[arg(long, value_name = "FILE|JSON")]
    pub settings: Vec<String>,

    /// Choose settings, instruction and skill sources (user, project, local), separated by
    /// commas. Deny rules and limits from other sources still apply.
    #[arg(long, value_parser = blinkcode_config::Levels::read, value_name = "SOURCES")]
    pub setting_sources: Option<blinkcode_config::Levels>,

    /// Let the agent use the value of this variable in commands that name it. It never sees the
    /// value, and no other command has the variable
    #[arg(long, value_name = "NAME")]
    pub secret_env: Vec<String>,

    /// What the variables of `secret_env` held. They are gone from the environment.
    #[arg(skip)]
    pub secrets: Vec<(String, blinkcode_protocol::Secret)>,
    /// Where the person can type a secret.
    #[arg(skip)]
    pub secret_field: SecretField,

    /// Attach a file or a folder listing
    #[arg(short = 'f', long = "file", value_name = "FILE")]
    pub file: Vec<PathBuf>,

    /// Attach an image
    #[arg(short = 'i', long = "image", value_name = "FILE")]
    pub image: Vec<PathBuf>,

    /// Add MCP servers for this run from a .mcp.json file or inline JSON
    #[arg(long, num_args = 1.., value_name = "FILE|JSON")]
    pub mcp_config: Vec<String>,

    /// Define agents the model can start using a file or inline JSON, such as
    /// {"tester": {"description": "Runs the tests", "prompt": "You run tests."}}
    #[arg(long, value_name = "FILE|JSON")]
    pub agents: Option<String>,

    /// Trust this folder's hooks, servers, rules and settings for this run. Pull request builds
    /// use only the base branch's versions.
    #[arg(long)]
    pub trust: bool,

    /// Choose a saved sign-in
    #[arg(long, value_name = "NAME")]
    pub profile: Option<String>,

    /// Log debug information. Filter with --debug=model,hooks or --debug=!model.
    #[arg(long, value_parser = crate::debug_log::wanted, value_name = "PARTS", num_args = 0..=1, require_equals = true, default_missing_value = "all")]
    pub debug: Option<crate::debug_log::Wanted>,

    /// Write debug logs to this file
    #[arg(long, value_name = "FILE")]
    pub debug_file: Option<PathBuf>,

    /// Print progress to stderr
    #[arg(long)]
    pub verbose: bool,

    /// What the person should know that happened before the session, such as a new worktree.
    #[arg(skip)]
    pub began: Vec<String>,

    /// The program went into a worktree, so the person is somewhere else than the session.
    #[arg(skip)]
    pub in_worktree: bool,
}

impl RunArgs {
    /// Names every file from the folder the person is in, because the program is about to go
    /// into another one.
    pub fn name_from(&mut self, folder: &Path) {
        let files = [
            &mut self.output_last_message,
            &mut self.system_prompt_file,
            &mut self.append_system_prompt_file,
            &mut self.append_agent_prompt_file,
        ];
        let files = files.into_iter().filter_map(Option::as_mut);
        for path in files.chain(&mut self.add_dir).chain(&mut self.file).chain(&mut self.image) {
            *path = folder.join(&*path);
        }
        // These are a file or JSON.
        let texts = self.output_schema.iter_mut().chain(&mut self.agents);
        for text in texts.chain(&mut self.settings).chain(&mut self.mcp_config) {
            if let Some(path) = Some(folder.join(&*text)).filter(|path| path.is_file()) {
                *text = path.to_string_lossy().into_owned();
            }
        }
    }
}

/// Said where nobody can choose from the list.
pub const WHICH_SESSION: &str =
    "--resume needs a session here: --resume <ID or name>. Use --continue for the most recent one.";

impl RunArgs {
    /// The command that goes on with this session, from the folder the person is in.
    pub fn to_come_back(&self, id: &str) -> String {
        format!("blinkcode {}--resume {id}", if self.in_worktree { "--worktree " } else { "" })
    }

    /// `--resume` alone: the person wants to choose from the list.
    pub fn wants_the_list(&self) -> bool {
        self.resume.as_deref().is_some_and(|text| text.trim().is_empty())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
    StreamJson,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum InputFormat {
    #[default]
    Text,
    StreamJson,
}

/// What a run can do without.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Extra {
    WebSearch,
    Agents,
    Notes,
}

fn effort(text: &str) -> Result<Effort, String> {
    word(text).ok_or_else(|| "use off, minimal, low, medium, high, xhigh or max".into())
}

/// Takes the names on the screen and the ones that settings and scripts for other tools use.
pub fn permission_mode(text: &str) -> Result<PermissionMode, String> {
    match text.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
        "default" | "manual" | "askfirst" => Ok(PermissionMode::Default),
        "acceptedits" => Ok(PermissionMode::AcceptEdits),
        "plan" => Ok(PermissionMode::Plan),
        "auto" => Ok(PermissionMode::Auto),
        "dontask" | "allowedonly" => Ok(PermissionMode::DontAsk),
        "bypass" | "bypasspermissions" | "fullaccess" => Ok(PermissionMode::Bypass),
        _ => Err("use ask-first, accept-edits, plan, auto, allowed-only or full-access".into()),
    }
}

fn word<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(text.to_ascii_lowercase())).ok()
}

pub fn dollars(text: &str) -> Result<f64, String> {
    match text.trim_start_matches('$').parse::<f64>() {
        Ok(usd) if usd.is_finite() && usd > 0.0 => Ok(usd),
        _ => Err("use an amount above 0, such as 2.50, or leave the option out for no limit".into()),
    }
}

fn duration(text: &str) -> Result<Duration, String> {
    let wrong = || "use a number with s, m or h, such as 90s, 30m or 2h".to_owned();
    let unit = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let count: u64 = text[..text.len() - unit.len()].parse().map_err(|_| wrong())?;
    let seconds = match unit {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3_600,
        _ => return Err(wrong()),
    };
    match count.checked_mul(seconds) {
        Some(total) if total > 0 => Ok(Duration::from_secs(total)),
        _ => Err(wrong()),
    }
}

impl RunArgs {
    pub fn mode(&self) -> Option<PermissionMode> {
        if self.dangerously_skip_permissions { Some(PermissionMode::Bypass) } else { self.permission_mode }
    }
}

/// Takes rules apart that were given in one text, at commas and spaces outside parentheses.
pub fn split_rules(given: &[String]) -> Vec<String> {
    let mut rules = Vec::new();
    for text in given {
        let mut depth = 0i32;
        let mut rule = String::new();
        for c in text.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth <= 0 && (c == ',' || c.is_whitespace()) {
                rules.push(std::mem::take(&mut rule));
            } else {
                rule.push(c);
            }
        }
        rules.push(rule);
    }
    rules.retain(|rule| !rule.is_empty());
    rules
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{CommandFactory, Parser};

    #[derive(Debug, Parser)]
    #[command(args_conflicts_with_subcommands = true)]
    struct Program {
        #[command(flatten)]
        run: RunArgs,
    }

    fn parse(args: &[&str]) -> RunArgs {
        Program::try_parse_from(std::iter::once("blinkcode").chain(args.iter().copied())).unwrap().run
    }

    #[test]
    fn the_definition_is_sound() {
        Program::command().debug_assert();
    }

    #[test]
    fn a_prompt_can_stand_before_or_after_the_options() {
        assert_eq!(parse(&["-p", "fix it", "--model", "m"]).prompt.as_deref(), Some("fix it"));
        assert_eq!(parse(&["-p", "--model", "m", "fix it"]).prompt.as_deref(), Some("fix it"));
        assert_eq!(parse(&["-p", "--allowed-tools", "Read", "--", "fix"]).prompt.as_deref(), Some("fix"));
        assert_eq!(parse(&["-p", "--", "--help me"]).prompt.as_deref(), Some("--help me"));
    }

    /// CC-034, CC-035, CC-036, CC-050
    #[test]
    fn words_of_other_tools_are_understood() {
        assert_eq!(parse(&["--permission-mode", "acceptEdits"]).mode(), Some(PermissionMode::AcceptEdits));
        assert_eq!(parse(&["--permission-mode", "bypassPermissions"]).mode(), Some(PermissionMode::Bypass));
        assert_eq!(parse(&["--permission-mode", "dont-ask"]).mode(), Some(PermissionMode::DontAsk));
        assert_eq!(parse(&["--dangerously-skip-permissions"]).mode(), Some(PermissionMode::Bypass));
        assert_eq!(parse(&["--effort", "xhigh"]).effort, Some(Effort::Xhigh));
        assert_eq!(parse(&["--max-budget-usd", "$2.50"]).max_budget_usd, Some(2.5));
        assert_eq!(parse(&["--max-time", "30m"]).max_time, Some(Duration::from_secs(1_800)));
    }

    #[test]
    fn values_that_mean_nothing_are_refused() {
        for args in [
            ["--effort", "huge"],
            ["--permission-mode", "yolo"],
            ["--max-budget-usd", "0"],
            ["--max-budget-usd", "NaN"],
            ["--max-turns", "0"],
            ["--max-time", "3d"],
            ["--max-time", "0s"],
        ] {
            assert!(Program::try_parse_from(["blinkcode", args[0], args[1]]).is_err(), "{args:?}");
        }
    }

    /// CC-038
    #[test]
    fn rules_can_come_in_one_text_or_in_several() {
        let given = ["Bash(git log *),Read".to_owned(), "Edit Bash(npm run build)".to_owned()];
        assert_eq!(split_rules(&given), ["Bash(git log *)", "Read", "Edit", "Bash(npm run build)"]);
    }
}
