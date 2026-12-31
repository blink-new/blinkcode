//! The arguments of a run and of a session, without the subcommands of the program.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_protocol::{Effort, PermissionMode};
use clap::{Args, ValueEnum};

/// Printed below the options.
pub const EXIT_CODES: &str = "Exit codes of -p: 0 done, 1 failed, 2 wrong usage, 3 sign-in, 4 payment, 5 turn limit, \
                              6 budget limit,\n7 provider not available, 8 refused, 9 answer doesn't fit the \
                              schema, 10 out of time, 11 a review found something, 130 and 143 interrupted, 141 reader gone";

/// What to do and how. The program adds its subcommands beside it.
#[derive(Debug, Clone, Args)]
pub struct RunArgs {
    /// What to do. Put it before options that take several values, or behind `--`
    pub prompt: Option<String>,

    /// Do the task without the screen, print the answer and exit
    #[arg(short = 'p', long)]
    pub print: bool,

    /// What to print: the answer, one JSON object at the end, or every event as a JSON line
    #[arg(long, value_enum, default_value_t, value_name = "FORMAT")]
    pub output_format: OutputFormat,

    /// What to read: text, or commands as JSON lines
    #[arg(long, value_enum, default_value_t, value_name = "FORMAT")]
    pub input_format: InputFormat,

    /// With stream-json, also print text while it is written
    #[arg(long)]
    pub include_partial_messages: bool,

    /// With stream-json, also print when hooks run and how they end
    #[arg(long)]
    pub include_hook_events: bool,

    /// With stream-json on both sides, print each prompt back when its turn begins
    #[arg(long)]
    pub replay_user_messages: bool,

    /// Somebody answers: questions come as events and wait for an answer on stdin. Needs
    /// stream-json on both sides
    #[arg(long)]
    pub attended: bool,

    /// Hold the answer to a JSON Schema: a file, or the schema itself
    #[arg(long, visible_alias = "json-schema", value_name = "FILE|JSON")]
    pub output_schema: Option<String>,

    /// Write the answer to this file too
    #[arg(short = 'o', long, value_name = "FILE")]
    pub output_last_message: Option<PathBuf>,

    /// Go on with the last session of this folder
    #[arg(short = 'c', long = "continue", conflicts_with = "resume")]
    pub continue_last: bool,

    /// Go on with a session, by its id, the beginning of its id, or its name
    #[arg(short = 'r', long, value_name = "SESSION")]
    pub resume: Option<String>,

    /// With --continue or --resume, work on a copy and leave the session as it is
    #[arg(long)]
    pub fork_session: bool,

    /// The id for a new session
    #[arg(long, value_name = "ID")]
    pub session_id: Option<String>,

    /// The name for a new session
    #[arg(short = 'n', long, value_name = "NAME")]
    pub name: Option<String>,

    /// Leave no session file behind
    #[arg(long, visible_alias = "ephemeral", conflicts_with_all = ["continue_last", "resume"])]
    pub no_session_persistence: bool,

    /// The model. `provider:model` takes it from another provider of your settings
    #[arg(long, value_name = "NAME")]
    pub model: Option<String>,

    /// Models to ask, in this order, when the first one can't answer
    #[arg(long, value_delimiter = ',', value_name = "NAMES")]
    pub fallback_model: Vec<String>,

    /// How hard the model thinks: off, minimal, low, medium, high, xhigh or max
    #[arg(long, value_parser = effort, value_name = "LEVEL")]
    pub effort: Option<Effort>,

    /// What may happen without a question: default, acceptEdits, plan, auto, dontAsk or bypass
    #[arg(long, value_parser = permission_mode, value_name = "MODE")]
    pub permission_mode: Option<PermissionMode>,

    /// The same as --permission-mode bypass: no questions. Commands stay in the sandbox
    #[arg(long, conflicts_with = "permission_mode")]
    pub dangerously_skip_permissions: bool,

    /// Rules for what runs without a question, such as "Bash(git log *)" Read
    #[arg(long, visible_alias = "allowedTools", num_args = 1.., value_name = "RULE")]
    pub allowed_tools: Vec<String>,

    /// Rules for what never runs. A bare tool name takes the tool away
    #[arg(long, visible_alias = "disallowedTools", num_args = 1.., value_name = "RULE")]
    pub disallowed_tools: Vec<String>,

    /// The only built-in tools to offer, separated by commas. Empty for none
    #[arg(long, value_name = "NAMES")]
    pub tools: Option<String>,

    /// Leave these out for this run: web-search, agents, notes
    #[arg(long, value_enum, value_delimiter = ',', value_name = "NAMES")]
    pub without: Vec<Extra>,

    /// Only the built-in tools: no hooks, skills, agents, instructions, notes or MCP servers of
    /// yours or the project. Settings, sign-in and the company's rules still count
    #[arg(long, visible_alias = "safe")]
    pub bare: bool,

    /// More folders to read and change
    #[arg(long, num_args = 1.., value_name = "FOLDER")]
    pub add_dir: Vec<PathBuf>,

    /// Stop after this many model calls for a prompt
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..), value_name = "N")]
    pub max_turns: Option<u32>,

    /// Stop before the run costs more than this, subagents included
    #[arg(long, value_parser = dollars, value_name = "DOLLARS")]
    pub max_budget_usd: Option<f64>,

    /// Stop after this many tokens, read and written together
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..), value_name = "N")]
    pub max_tokens: Option<u64>,

    /// Stop after this time, such as 90s, 30m or 2h
    #[arg(long, value_parser = duration, value_name = "TIME")]
    pub max_time: Option<Duration>,

    /// Use this text in place of our own instructions
    #[arg(long, value_name = "TEXT")]
    pub system_prompt: Option<String>,

    /// The same, from a file
    #[arg(long, value_name = "FILE", conflicts_with = "system_prompt")]
    pub system_prompt_file: Option<PathBuf>,

    /// Add this text to the instructions
    #[arg(long, value_name = "TEXT")]
    pub append_system_prompt: Option<String>,

    /// The same, from a file. Its text comes first
    #[arg(long, value_name = "FILE")]
    pub append_system_prompt_file: Option<PathBuf>,

    /// More settings for this run: a file, or JSON
    #[arg(long, value_name = "FILE|JSON")]
    pub settings: Vec<String>,

    /// Whose settings, instructions and skills count: user, project, local, or some of them with
    /// commas. Refusals and limits of the others stay
    #[arg(long, value_parser = blinkcode_config::Levels::read, value_name = "SOURCES")]
    pub setting_sources: Option<blinkcode_config::Levels>,

    /// Attach a file, or a folder's list of names
    #[arg(short = 'f', long = "file", value_name = "FILE")]
    pub file: Vec<PathBuf>,

    /// Attach a picture
    #[arg(short = 'i', long = "image", value_name = "FILE")]
    pub image: Vec<PathBuf>,

    /// MCP servers for this run, beside yours: a file in the form of .mcp.json, or JSON
    #[arg(long, num_args = 1.., value_name = "FILE|JSON")]
    pub mcp_config: Vec<String>,

    /// Agents the model may start: a file, or JSON such as
    /// {"tester": {"description": "Runs the tests", "prompt": "You run tests."}}
    #[arg(long, value_name = "FILE|JSON")]
    pub agents: Option<String>,

    /// Let what this folder brings count for this run: its hooks, servers, rules and settings
    #[arg(long)]
    pub trust: bool,

    /// The saved sign-in to use
    #[arg(long, value_name = "NAME")]
    pub profile: Option<String>,

    /// Write down what the program does. For some parts only: --debug=model,hooks or --debug=!model
    #[arg(long, value_parser = crate::debug_log::wanted, value_name = "PARTS", num_args = 0..=1, require_equals = true, default_missing_value = "all")]
    pub debug: Option<crate::debug_log::Wanted>,

    /// The same, into this file
    #[arg(long, value_name = "FILE")]
    pub debug_file: Option<PathBuf>,

    /// Say on stderr what happens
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

/// Takes our names and the ones scripts for other tools use.
fn permission_mode(text: &str) -> Result<PermissionMode, String> {
    match text.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
        "default" | "manual" => Ok(PermissionMode::Default),
        "acceptedits" => Ok(PermissionMode::AcceptEdits),
        "plan" => Ok(PermissionMode::Plan),
        "auto" => Ok(PermissionMode::Auto),
        "dontask" => Ok(PermissionMode::DontAsk),
        "bypass" | "bypasspermissions" => Ok(PermissionMode::Bypass),
        _ => Err("use default, acceptEdits, plan, auto, dontAsk or bypass".into()),
    }
}

fn word<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(text.to_ascii_lowercase())).ok()
}

fn dollars(text: &str) -> Result<f64, String> {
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
