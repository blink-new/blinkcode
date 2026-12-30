# Permissions parity

| Row | Implementation | Proof |
|---|---|---|
| CC-438, CC-440–445 | `RuleSet` parses allow, ask, deny and managed rules in the documented order. | `rules::tests::deny_precedes_ask_and_allow` |
| CC-581, CC-594, CX-156–157 | Public Claude-style rules accept bare tools, server-wide MCP rules, spelling diagnostics and safe suggestions. | `rules::tests::bare_tool_rules_match_every_use`, `tests::malformed_rule_never_widens_access` |
| OC-081–085 | Deny wins, asks remain asks, and a compound shell command is checked command by command. | `shell::compound_commands_are_not_one_approval` |
| AG-059–060 | Auto mode allows confined inspected and unknown programs, asks for destructive or dynamic commands, and rules are effect-specific. | `tests::auto_allows_confined_unknown_programs`, `tests::adversarial_shell_commands_fail_closed` |
| Config safety | `Config::cautious()` forces a question for every non-denied call and config rule origins stay attached. | `tests::config_cautious_forces_questions` |

The shell grammar is `tree-sitter-bash` 0.25.1, an MIT-licensed maintained grammar. It parses
POSIX shell and Bash syntax into a tree, including pipelines, substitutions and redirects. Its
grammar and runtime add more binary size than a hand-written splitter, but they avoid the safety
failure of treating quoted operators as separators. PowerShell and cmd have different grammars,
so this crate treats those interpreters as opaque and asks instead of pretending POSIX parsing is
correct. A future Windows parser can be added behind the same `ShellParser` API.
