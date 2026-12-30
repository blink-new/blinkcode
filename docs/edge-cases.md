# Permission edge cases

The tests below name the safety corpus IDs they cover. Cases that require process spawning,
sandbox enforcement, prompt focus, or a symlink race belong to the engine and sandbox crates.
This crate reports the command facts that those layers need and fails closed when the facts are
not inspectable.

| IDs | Coverage |
|---|---|
| SAFE-020, 021, 026–030, 073–077, 097–101 | Tree-sitter parsing, substitutions, heredocs, environment prefixes, wrappers and bounded nesting. |
| SAFE-038–043, 078–079, 089–095 | Path normalization, protected paths, device paths, rule boundaries and loader variables. |
| SAFE-086–098 | Rule precedence, wildcard boundaries, confusables, option injection and operators. |
| SAFE-102–104, 115, 141 | Safe previews, size hashing, bidi/newline controls, filename data and environment redaction. |
| SAFE-147, 156, 161, 164–166, 204, 212–213 | Protected host paths and fail-closed decisions surfaced to sandbox integration. |
| AG-060, CC-581 | Malformed rules report a nearest correction and force a question, while bare tool and MCP-server rules remain valid. |

Prompt lifecycle rows SAFE-081–085, SAFE-105–113 and all terminal/load rows require the engine's
request IDs and the sandbox's process supervisor. They are intentionally not claimed by this
leaf crate.
