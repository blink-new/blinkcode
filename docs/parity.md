# Permissions parity

| Row | Implementation | Proof |
|---|---|---|
| CC-438, CC-440–445 | `RuleSet` parses allow, ask, deny and managed rules in the documented order. | `rules::precedence_and_invalid_rules_never_widen` |
| CX-156–157 | Public Claude-style rules are parsed and an explicit rule can be suggested. | `rules::prefix_rules_are_boundary_safe` |
| OC-081–085 | Deny wins, asks remain asks, and a compound shell command is checked command by command. | `shell::compound_commands_are_not_one_approval` |
| AG-059–060 | Auto mode allows confined inspected commands, asks for destructive or opaque commands, and rules are effect-specific. | `shell::auto_mode_keeps_destructive_commands_interactive` |

The shell grammar is `tree-sitter-bash` 0.25.1, an MIT-licensed maintained grammar. It parses
POSIX shell and Bash syntax into a tree, including pipelines, substitutions and redirects. Its
grammar and runtime add more binary size than a hand-written splitter, but they avoid the safety
failure of treating quoted operators as separators. PowerShell and cmd have different grammars,
so this crate treats those interpreters as opaque and asks instead of pretending POSIX parsing is
correct. A future Windows parser can be added behind the same `ShellParser` API.
