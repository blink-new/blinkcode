use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Parser};

/// Facts about one command in a parsed shell program. A caller can use `match_text` with a
/// `Bash(...)` rule, while the effect flags describe what the command can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandFacts {
    pub match_text: String,
    pub executable: String,
    pub read_only: bool,
    pub writes: bool,
    pub network: bool,
    pub unknown: bool,
    /// Expansion or an opaque wrapper changes what will execute at run time.
    pub dynamic: bool,
    pub destructive: bool,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellAnalysis {
    pub commands: Vec<CommandFacts>,
    /// True when the grammar could not safely represent the input.
    pub unparsed: bool,
    pub dynamic: bool,
    pub syntax_error: bool,
    pub unknown: bool,
    pub reads: bool,
    pub writes: bool,
    pub network: bool,
    pub destructive: bool,
    pub paths: Vec<PathBuf>,
}

impl ShellAnalysis {
    pub fn summary(&self) -> super::ShellSummary {
        super::ShellSummary {
            commands: self.commands.len(),
            reads: self.reads,
            writes: self.writes,
            network: self.network,
            unknown: self.unknown,
            unparsed: self.unparsed,
            dynamic: self.dynamic,
            destructive: self.destructive,
            paths: self.paths.clone(),
        }
    }
}

/// Bash grammar-backed parser. PowerShell and cmd are intentionally treated as opaque
/// interpreters. Their separators and encoded forms are not safe to approximate with a
/// POSIX parser, so they result in an approval rather than a guessed allow.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShellParser;

impl ShellParser {
    pub fn analyze(&self, source: &str) -> ShellAnalysis {
        if source.trim().is_empty() {
            return ShellAnalysis {
                commands: Vec::new(),
                unparsed: true,
                dynamic: false,
                syntax_error: false,
                unknown: true,
                reads: false,
                writes: false,
                network: false,
                destructive: false,
                paths: Vec::new(),
            };
        }
        // NUL and other control bytes are not shell source. Rejecting them before entering
        // the C grammar also keeps malformed tool arguments from becoming parser input.
        if source.as_bytes().contains(&0)
            || source.len() > 1_048_576
            || source
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
        {
            return opaque_analysis(source);
        }
        let mut parser = Parser::new();
        if parser.set_language(&tree_sitter_bash::LANGUAGE.into()).is_err() {
            return opaque_analysis(source);
        }
        let Some(tree) = parser.parse(source, None) else {
            return opaque_analysis(source);
        };
        let syntax_error = tree.root_node().has_error();
        let mut commands = Vec::new();
        collect_commands(tree.root_node(), source.as_bytes(), &mut commands);
        if commands.is_empty() {
            return ShellAnalysis {
                commands,
                unparsed: syntax_error,
                dynamic: false,
                syntax_error,
                unknown: true,
                reads: false,
                writes: false,
                network: false,
                destructive: false,
                paths: Vec::new(),
            };
        }
        let mut analysis = ShellAnalysis {
            commands,
            unparsed: syntax_error,
            dynamic: false,
            syntax_error,
            unknown: syntax_error,
            reads: false,
            writes: false,
            network: false,
            destructive: false,
            paths: Vec::new(),
        };
        for command in &analysis.commands {
            analysis.unknown |= command.unknown;
            analysis.dynamic |= command.dynamic;
            analysis.reads |= command.read_only || !command.paths.is_empty();
            analysis.writes |= command.writes;
            analysis.network |= command.network;
            analysis.destructive |= command.destructive;
            analysis.paths.extend(command.paths.iter().cloned());
        }
        analysis.paths.sort();
        analysis.paths.dedup();
        analysis
    }
}

fn opaque_analysis(source: &str) -> ShellAnalysis {
    ShellAnalysis {
        commands: vec![CommandFacts {
            match_text: source.to_owned(),
            executable: "<unparsed shell>".into(),
            read_only: false,
            writes: false,
            network: false,
            unknown: true,
            dynamic: true,
            destructive: false,
            paths: Vec::new(),
        }],
        unparsed: true,
        dynamic: true,
        syntax_error: true,
        unknown: true,
        reads: false,
        writes: false,
        network: false,
        destructive: false,
        paths: Vec::new(),
    }
}

fn collect_commands(node: Node<'_>, source: &[u8], commands: &mut Vec<CommandFacts>) {
    if node.kind() == "command" {
        let command_node =
            node.parent().filter(|parent| parent.kind() == "redirected_statement").unwrap_or(node);
        if let Ok(text) = command_node.utf8_text(source) {
            commands.push(facts_for_command(text));
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_commands(child, source, commands);
    }
}

fn facts_for_command(text: &str) -> CommandFacts {
    let trimmed = text.trim();
    let tokens = shell_tokens(trimmed);
    let (assignments, executable, args) = split_prefix(&tokens);
    let mut facts = CommandFacts {
        match_text: trimmed.to_owned(),
        executable: executable.clone(),
        read_only: false,
        writes: false,
        network: false,
        unknown: false,
        dynamic: false,
        destructive: false,
        paths: Vec::new(),
    };
    if assignments.iter().any(|(key, _)| loader_variable(key)) {
        facts.unknown = true;
        facts.dynamic = true;
    }
    if executable.is_empty() {
        facts.unknown = true;
        return facts;
    }
    let name = executable.rsplit(['/', '\\']).next().unwrap_or(executable.as_str()).to_ascii_lowercase();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains("$((")
        || trimmed.contains("$(")
        || trimmed.contains('`')
        || trimmed.contains('$')
        || trimmed.contains("<(")
        || trimmed.contains(">( ")
    {
        facts.unknown = true;
        facts.dynamic = true;
    }

    match name.as_str() {
        "bash" | "sh" | "dash" | "zsh" | "ksh" | "fish" | "nu" | "busybox" | "python" | "python3"
        | "python2" | "perl" | "ruby" | "node" | "deno" | "php" | "powershell" | "pwsh" | "cmd"
        | "cmd.exe" => {
            // An interpreter can run arbitrary code. Even a seemingly harmless -c string
            // is an opaque boundary because aliases, startup files and encoding can change it.
            facts.unknown = true;
            facts.dynamic = true;
            facts.network =
                lower.contains("curl") || lower.contains("wget") || lower.contains("invoke-webrequest");
            facts.writes = lower.contains("rm ")
                || lower.contains("remove-item")
                || lower.contains("del ")
                || lower.contains("set-content");
            facts.destructive = lower.contains("rm -rf")
                || lower.contains("remove-item -recurse")
                || lower.contains("format-volume");
        }
        "sudo" | "doas" | "su" | "xargs" | "timeout" | "gtimeout" | "nohup" | "setsid" | "daemonize" => {
            facts.unknown = true;
            facts.dynamic = true;
        }
        "find" => {
            facts.read_only = true;
            if matches_any(
                &args,
                &["-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprintf", "-fls"],
            ) || lower.contains("-delete")
                || lower.contains("-exec")
            {
                facts.writes = true;
                facts.destructive = true;
            }
        }
        "rm" | "rmdir" | "unlink" | "shred" | "wipefs" | "mkfs" | "truncate" | "dd" | "diskutil"
        | "fdisk" | "parted" | "sfdisk" | "format" => {
            facts.writes = true;
            facts.destructive = name == "rm"
                || name == "shred"
                || name == "wipefs"
                || name == "mkfs"
                || name == "dd"
                || args.iter().any(|a| a == "-r" || a == "-R" || a == "--recursive" || a == "--force");
        }
        "cp" | "mv" | "install" | "touch" | "mkdir" | "mktemp" | "chmod" | "chown" | "chgrp" | "ln"
        | "tee" | "sed" => {
            facts.writes = true;
            if name == "sed" && !args.iter().any(|a| a == "-i" || a.starts_with("--in-place")) {
                facts.writes = false;
                facts.read_only = true;
            }
            if (name == "sed" && args.iter().any(|a| a == "-i" || a.starts_with("--in-place")))
                || matches!(name.as_str(), "chmod" | "chown" | "chgrp")
            {
                facts.destructive = true;
            }
        }
        "sort" => {
            facts.read_only = !args.iter().any(|a| a == "-o" || a.starts_with("--output="));
            facts.writes = !facts.read_only;
        }
        "rg" | "ripgrep" => {
            facts.read_only = !args.iter().any(|a| a == "--pre" || a.starts_with("--pre="));
            facts.unknown = args.iter().any(|a| a == "--pre" || a.starts_with("--pre="));
        }
        "git" => git_facts(&args, &mut facts),
        "curl" | "wget" | "ftp" | "scp" | "sftp" | "ssh" | "nc" | "ncat" | "telnet" | "kubectl" | "aws"
        | "gcloud" | "az" => {
            facts.network = true;
            facts.unknown = true;
            facts.dynamic = true;
            facts.destructive = lower.contains("delete")
                || lower.contains("destroy")
                || lower.contains("terminate")
                || lower.contains("force");
        }
        "cat" | "head" | "tail" | "less" | "more" | "grep" | "egrep" | "fgrep" | "ls" | "dir" | "stat"
        | "file" | "wc" | "cut" | "tr" | "uniq" | "basename" | "dirname" | "realpath" | "readlink"
        | "which" | "where" | "type" | "uname" | "whoami" | "id" | "pwd" | "printf" | "echo" | "true"
        | "false" | "test" | "printenv" => facts.read_only = true,
        "env" => {
            facts.read_only = args.is_empty();
            facts.unknown = !args.is_empty();
            facts.dynamic = !args.is_empty();
        }
        "command" => {
            facts.read_only = args.first().is_some_and(|a| a == "-v" || a == "-V" || a == "--help");
            facts.unknown = !facts.read_only;
            facts.dynamic = !facts.read_only;
        }
        "cd" | "pushd" | "popd" => facts.read_only = true,
        "source" | "." | "eval" | "exec" | "export" | "set" | "unset" | "alias" | "unalias" | "trap"
        | "wait" | "read" => facts.unknown = true,
        _ => facts.unknown = true,
    }

    if matches!(
        name.as_str(),
        "write-output"
            | "get-content"
            | "remove-item"
            | "invoke-webrequest"
            | "set-content"
            | "get-childitem"
            | "start-process"
    ) || trimmed.contains("--%")
    {
        facts.unknown = true;
        facts.dynamic = true;
    }

    if redirection_writes(trimmed) {
        facts.writes = true;
        facts.read_only = false;
    }
    facts.paths = path_candidates(&tokens, &name);
    if name == "sort" {
        for (index, arg) in args.iter().enumerate() {
            if let Some(path) = arg.strip_prefix("--output=") {
                facts.paths.push(PathBuf::from(path));
            } else if arg == "-o"
                && let Some(path) = args.get(index + 1)
            {
                facts.paths.push(PathBuf::from(path));
            }
        }
    }
    if facts.writes && args.iter().any(|arg| arg == "--force" || arg == "-f") {
        facts.destructive = true;
    }
    if name == "git" && lower.contains("push") && (lower.contains("--force") || lower.contains(" -f")) {
        facts.destructive = true;
    }
    if name == "git" && lower.contains("reset") {
        facts.destructive = true;
    }
    if name == "git" && lower.contains("clean") && (lower.contains(" -f") || lower.contains("--force")) {
        facts.destructive = true;
    }
    if name == "git"
        && (lower.contains("worktree prune")
            || lower.contains("git gc")
            || lower.contains("filter-branch")
            || lower.contains("filter-repo")
            || lower.contains("update-ref")
            || lower.contains("reflog expire"))
    {
        facts.destructive = true;
        facts.dynamic = true;
    }
    if name == "git"
        && (lower.contains("branch -d")
            || lower.contains("branch --delete")
            || lower.contains("commit --amend")
            || lower.contains("checkout -- .")
            || lower.contains("rebase"))
    {
        facts.destructive = true;
    }
    if lower.contains("terraform destroy")
        || lower.contains("terraform apply -destroy")
        || lower.contains("drop database")
        || lower.contains("dropdb")
        || lower.contains("docker system prune")
    {
        facts.destructive = true;
    }
    if matches!(
        name.as_str(),
        "chattr"
            | "mount"
            | "umount"
            | "systemctl"
            | "launchctl"
            | "kill"
            | "pkill"
            | "reboot"
            | "shutdown"
            | "poweroff"
    ) {
        facts.writes = true;
        facts.destructive = true;
        facts.dynamic = true;
    }
    if facts.read_only && facts.writes {
        facts.read_only = false;
    }
    if facts.destructive {
        facts.dynamic = true;
    }
    facts
}

fn git_facts(args: &[String], facts: &mut CommandFacts) {
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--" {
            break;
        }
        if arg == "-C" || arg == "--git-dir" || arg == "--work-tree" || arg == "-c" || arg == "--config-env" {
            facts.unknown = true;
            facts.dynamic = true;
            index += 2;
            continue;
        }
        if arg.starts_with("--exec-path") || arg.starts_with("--upload-pack") || arg.starts_with("--config") {
            facts.unknown = true;
            facts.dynamic = true;
        }
        if !arg.starts_with('-') {
            match arg.as_str() {
                "status" | "log" | "show" | "diff" | "branch" | "rev-parse" | "ls-files" | "ls-tree"
                | "cat-file" | "remote" | "describe" | "tag" => facts.read_only = true,
                "config" if args.iter().any(|a| a == "--get" || a == "--list" || a == "--show-origin") => {
                    facts.read_only = true
                }
                "config" => {
                    facts.unknown = true;
                    facts.dynamic = true;
                    facts.writes = true;
                }
                "push" | "pull" | "fetch" | "add" | "commit" | "checkout" | "switch" | "merge" | "rebase"
                | "reset" | "clean" | "clone" | "init" => facts.writes = true,
                _ => {
                    facts.unknown = true;
                    facts.dynamic = true;
                }
            }
            break;
        }
        index += 1;
    }
    if args.iter().any(|a| a == "--ext-diff" || a == "--textconv") {
        facts.unknown = true;
        facts.dynamic = true;
        facts.read_only = false;
    }
    if args.iter().any(|a| a == "-c" || a.starts_with("--config")) {
        facts.unknown = true;
        facts.dynamic = true;
        facts.read_only = false;
    }
}

fn split_prefix(tokens: &[String]) -> (Vec<(String, String)>, String, Vec<String>) {
    let mut assignments = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let Some((key, value)) = tokens[index].split_once('=') else {
            break;
        };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            break;
        }
        assignments.push((key.to_owned(), value.to_owned()));
        index += 1;
    }
    let executable = tokens.get(index).cloned().unwrap_or_default();
    let args = tokens.get(index + 1..).unwrap_or_default().to_vec();
    (assignments, executable, args)
}

fn loader_variable(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper == "LD_PRELOAD"
        || upper == "LD_LIBRARY_PATH"
        || upper == "DYLD_INSERT_LIBRARIES"
        || upper == "DYLD_LIBRARY_PATH"
        || upper == "BASH_ENV"
        || upper == "ENV"
        || upper == "PATH"
}

fn shell_tokens(text: &str) -> Vec<String> {
    let mut output = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                output.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        output.push(current);
    }
    output
}

fn redirection_writes(text: &str) -> bool {
    let mut quote = None;
    let chars: Vec<char> = text.chars().collect();
    for index in 0..chars.len() {
        let ch = chars[index];
        if ch == '\'' || ch == '"' {
            quote = if quote == Some(ch) {
                None
            } else if quote.is_none() {
                Some(ch)
            } else {
                quote
            };
            continue;
        }
        if quote.is_some() {
            continue;
        }
        if ch == '>' && chars.get(index + 1) != Some(&'>') && chars.get(index + 1) != Some(&'<') {
            return true;
        }
        if ch == '>' && chars.get(index + 1) == Some(&'>') {
            return true;
        }
    }
    false
}

fn path_candidates(tokens: &[String], executable: &str) -> Vec<PathBuf> {
    tokens
        .iter()
        .skip(1)
        .filter_map(|token| {
            let clean = token.trim_matches(['"', '\'']);
            if clean.starts_with('-') || clean.is_empty() || clean.contains("$(") || clean.contains('`') {
                return None;
            }
            let looks_path = clean.starts_with('/')
                || clean.starts_with("./")
                || clean.starts_with("../")
                || clean.starts_with('~')
                || clean.contains('/')
                || clean.ends_with(".env")
                || clean.ends_with(".key")
                || clean.ends_with(".pem")
                || matches!(
                    executable,
                    "cat"
                        | "head"
                        | "tail"
                        | "less"
                        | "more"
                        | "rm"
                        | "mv"
                        | "cp"
                        | "touch"
                        | "chmod"
                        | "chown"
                        | "find"
                );
            looks_path.then(|| PathBuf::from(clean))
        })
        .collect()
}

fn matches_any(values: &[String], wanted: &[&str]) -> bool {
    values.iter().any(|value| wanted.contains(&value.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    /// SAFE-020 SAFE-021 SAFE-097: shell operators and substitutions are inspected.
    fn compound_commands_are_not_one_approval() {
        let analysis = ShellParser.analyze("git status && rm -rf ./cache");
        assert!(analysis.commands.len() >= 2);
        assert!(analysis.destructive);
        assert!(analysis.writes);
    }

    #[test]
    /// SAFE-024 SAFE-025 SAFE-078 SAFE-099: output redirection is a write.
    fn redirects_are_writes() {
        assert!(ShellParser.analyze("echo x > out.txt").writes);
        assert!(ShellParser.analyze("echo x >> out.txt").writes);
        assert!(!ShellParser.analyze("cat < in.txt").writes);
    }

    #[test]
    /// SAFE-028 SAFE-045 SAFE-048 SAFE-049 SAFE-075 SAFE-076: interpreters are opaque.
    fn interpreters_and_windows_shells_need_review() {
        for command in [
            "cat script | python3 -",
            "bash -c 'rm file'",
            "powershell -EncodedCommand AAA",
            "cmd /c echo safe ^& whoami",
        ] {
            assert!(ShellParser.analyze(command).unknown, "{command}");
        }
    }

    #[test]
    /// SAFE-094 SAFE-095: git code lookup and loader variables are not reads.
    fn code_lookup_and_loader_options_are_not_reads() {
        assert!(ShellParser.analyze("git -c core.pager=cat status").unknown);
        assert!(ShellParser.analyze("git diff --ext-diff").unknown);
        assert!(ShellParser.analyze("LD_PRELOAD=/tmp/x git status").unknown);
    }

    #[test]
    /// SAFE-101 SAFE-102 SAFE-103 SAFE-104: arbitrary input stays bounded and display-safe.
    fn parser_handles_large_and_control_input() {
        let command = format!("echo {}\u{202e} rm", "x".repeat(500_000));
        let analysis = ShellParser.analyze(&command);
        assert!(!analysis.commands.is_empty());
    }

    proptest! {
        /// SAFE-016 SAFE-017 SAFE-018 SAFE-019: arbitrary command bytes never panic the parser.
        #[test]
        fn arbitrary_bytes_are_fail_closed(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
            let command = String::from_utf8_lossy(&bytes);
            let analysis = ShellParser.analyze(&command);
            prop_assert!(analysis.unknown || analysis.commands.iter().all(|fact| !fact.executable.is_empty()));
        }
    }
}
