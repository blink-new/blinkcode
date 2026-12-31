//! `-h` is one screen with what people really need, and `--help` has everything in groups. The words are those
//! of the commands and options themselves.

use std::ffi::OsString;

use clap::Command;

const EXAMPLES: &str = "Examples:
  blinkcode                            Start in this folder
  blinkcode \"fix the failing test\"     Start with a first prompt
  blinkcode -p \"what does this do?\"    Print one answer, for scripts";

/// What `-h` shows, with shorter words where the usual ones need more than a row.
const FEW_COMMANDS: [(&str, &str); 5] = [
    ("login", ""),
    ("usage", ""),
    ("doctor", "Check your installation, settings, network and sign-in"),
    ("models", "List models with their prices"),
    ("mcp", ""),
];
const FEW_OPTIONS: [(&str, &str); 5] = [
    ("print", "Print the answer and exit"),
    ("continue_last", ""),
    ("resume", "Resume a session, or choose one from a list"),
    ("model", "Choose a model"),
    ("permission_mode", "ask-first, accept-edits, plan, auto, full-access"),
];

/// Every option of a run. One that stands nowhere here would come below `Options`, and a test refuses that.
const GROUPS: [(&str, &[&str]); 8] = [
    (
        "Scripts",
        &[
            "print",
            "output_format",
            "input_format",
            "include_partial_messages",
            "include_hook_events",
            "replay_user_messages",
            "attended",
            "output_schema",
            "output_last_message",
        ],
    ),
    (
        "Sessions",
        &[
            "continue_last",
            "resume",
            "fork_session",
            "session_id",
            "name",
            "no_session_persistence",
            "worktree",
        ],
    ),
    ("Model", &["model", "fallback_model", "effort"]),
    (
        "Permissions",
        &[
            "permission_mode",
            "dangerously_skip_permissions",
            "allowed_tools",
            "disallowed_tools",
            "tools",
            "add_dir",
            "trust",
        ],
    ),
    (
        "Settings",
        &[
            "settings",
            "managed_settings",
            "setting_sources",
            "without",
            "bare",
            "mcp_config",
            "agents",
            "profile",
        ],
    ),
    ("Limits", &["max_turns", "max_budget_usd", "max_tokens", "max_time"]),
    (
        "Prompt and instructions",
        &[
            "file",
            "image",
            "system_prompt",
            "system_prompt_file",
            "append_system_prompt",
            "append_system_prompt_file",
            "append_agent_prompt",
            "append_agent_prompt_file",
        ],
    ),
    ("Screen and logs", &["plain", "inline", "no_motion", "verbose", "debug", "debug_file"]),
];

/// The command line with its help. `given` is what the person typed. A command of its own keeps its own help,
/// and a start without any of this costs nothing.
pub fn with(command: Command, given: &[OsString]) -> Command {
    let options = || given.iter().map(|word| word.to_string_lossy()).take_while(|word| word != "--");
    // Also among others: `-ph`.
    let is_short = |word: &str| word.starts_with('-') && !word.starts_with("--") && word.contains('h');
    let page = if options().any(|word| word == "--help" || word == "help") {
        all(command.clone()).render_help()
    } else if options().any(|word| is_short(&word)) {
        few(command.clone()).render_help()
    } else {
        return command;
    };
    command.override_help(page)
}

/// Everything, each option in its group.
fn all(command: Command) -> Command {
    command.mut_args(|arg| {
        let name = arg.get_id().as_str();
        match GROUPS.iter().find(|(_, names)| names.contains(&name)) {
            Some((group, _)) => arg.help_heading(*group),
            None => arg,
        }
    })
}

/// What it is, how it is started, and the ten things that people really need.
fn few(command: Command) -> Command {
    let words = |of: &[(&str, &'static str)], name: &str| {
        of.iter().find(|(known, _)| *known == name).map(|(_, words)| *words)
    };
    command
        .mut_args(|arg| match words(&FEW_OPTIONS, arg.get_id().as_str()) {
            None => arg.hide(true),
            Some("") => arg,
            Some(short) => arg.help(short),
        })
        .mut_subcommands(|command| match words(&FEW_COMMANDS, command.get_name()) {
            None => command.hide(true),
            Some("") => command,
            Some(short) => command.about(short),
        })
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .help_template(format!("{{about}}\n\n{EXAMPLES}\n\n{{all-args}}\n\nblinkcode --help shows all"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use clap::CommandFactory;

    use super::*;

    fn lines(command: Command, width: usize) -> Vec<String> {
        let page = command.term_width(width).render_help().to_string();
        page.lines().map(|line| line.trim_end().to_owned()).collect()
    }

    /// 2N11: it fits into the usual window with the line it was typed in, and the prompt that follows.
    #[test]
    fn the_short_one_is_one_screen() {
        let page = lines(few(crate::Arguments::command()), 80);
        let text = page.join("\n");
        assert!(
            page.len() <= 22 && page.iter().all(|line| line.chars().count() <= 80),
            "{}\n{text}",
            page.len()
        );
        assert_eq!(text.matches("  blinkcode").count(), 3, "{text}");
        for (name, _) in FEW_COMMANDS {
            assert!(text.contains(&format!("\n  {name} ")), "{name}: {text}");
        }
        for name in
            ["--print", "--continue", "--resume [<SESSION>]", "--model <NAME>", "--permission-mode <MODE>"]
        {
            assert!(text.contains(name), "{name}: {text}");
        }
        assert!(text.ends_with("\nblinkcode --help shows all"), "{text}");
    }

    /// 2N11: no line is longer than the window, so the terminal never breaks a word.
    #[test]
    fn both_break_their_lines_between_words() {
        for width in [60, 80, 100] {
            for page in [few(crate::Arguments::command()), all(crate::Arguments::command())] {
                let page = lines(page, width);
                let example = |line: &str| line.starts_with("  blinkcode ");
                let long = page.iter().find(|line| line.chars().count() > width && !example(line));
                assert!(long.is_none(), "{width}: {long:?}");
            }
        }
    }

    /// 2N11: every option stands in a group, and only what belongs to every command stands in none.
    #[test]
    fn every_option_has_its_group() {
        let command = all(crate::Arguments::command());
        let alone =
            command.get_arguments().filter(|arg| arg.get_help_heading().is_none() && !arg.is_positional());
        assert_eq!(alone.map(|arg| arg.get_id().as_str()).collect::<Vec<_>>(), ["folder"]);
        for name in
            GROUPS.iter().flat_map(|(_, names)| *names).chain(FEW_OPTIONS.iter().map(|(name, _)| name))
        {
            assert!(command.get_arguments().any(|arg| arg.get_id() == name), "there is no {name}");
        }
        for (name, _) in FEW_COMMANDS {
            assert!(command.find_subcommand(name).is_some(), "there is no {name}");
        }
        let text = lines(command, 80).join("\n");
        let mut rest = text.as_str();
        for (group, _) in GROUPS {
            rest = rest.split_once(&format!("\n{group}:\n")).unwrap_or_else(|| panic!("{group}: {text}")).1;
        }
    }
}
