# Where the source ids come from

Public documentation of four programs, read on December 30, 2026: `CC` Claude Code, `CX` Codex CLI, `OC` OpenCode, `AG` Antigravity.
Each id is used exactly once, in a feature or in [not-planned.md](not-planned.md); `cargo run -p xtask -- ledger` checks it.

| ID | Named there | Page |
|---|---|---|
| CC-001 | Interactive session | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-002 | Start with a prompt | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-003 | Print mode | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-004 | Piped stdin | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-005 | Continue last session | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-006 | Resume by ID or name | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-007 | Subcommand typo hint | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-008 | `update` / `upgrade` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-009 | `install [stable\|latest\|x.y.z]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-010 | `auth login` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-011 | `auth logout` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-012 | `auth status` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-013 | `setup-token` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-014 | `doctor` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-015 | `import [codex\|gemini\|cursor]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-016 | `purge [path]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-017 | `accept-program [path]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-018 | `agents` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-019 | `attach <id\|name>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-020 | `logs <id\|name>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-021 | `stop` / `kill <id>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-022 | `rm <id>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-023 | `respawn <id>\|--all` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-024 | `daemon status\|logs\|run\|stop --any [--keep-workers]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-025 | `auto-mode defaults\|config\|reset\|critique` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-026 | `mcp` command group | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-027 | `plugin` command group | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-028 | `ultrareview [target]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-029 | `remote-control` / `rc` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-030 | `self-hosted-runner` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-031 | `self-hosted-agent-proxy` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-032 | `gateway --config gateway.yaml` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-033 | `--model <alias\|id>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-034 | `--effort <level>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-035 | `--permission-mode <mode>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-036 | `--dangerously-skip-permissions` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-037 | `--allow-dangerously-skip-permissions` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-038 | `--allowedTools` / `--allowed-tools` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-039 | `--disallowedTools` / `--disallowed-tools` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-040 | `--tools <list>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-041 | `--add-dir <dirs…>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-042 | `--output-format text\|json\|stream-json` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-043 | `--input-format text\|stream-json` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-044 | `--include-partial-messages` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-045 | `--include-hook-events` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-046 | `--replay-user-messages` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-047 | `--forward-subagent-text` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-048 | `--json-schema <schema>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-049 | `--max-turns <n>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-050 | `--max-budget-usd <n>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-051 | `--append-system-prompt[-file]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-052 | `--system-prompt[-file]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-053 | `--system-prompt-snapshot on\|off` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-054 | `--append-subagent-system-prompt[-file]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-055 | `--exclude-dynamic-system-prompt-sections` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-056 | `--fallback-model a,b` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-057 | `--fork-session` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-058 | `--session-id <uuid>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-059 | `-n` / `--name <name>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-060 | `--no-session-persistence` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-061 | `--from-pr [n\|url]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-062 | `-w` / `--worktree [name\|#pr\|url]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-063 | `--tmux[=classic]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-064 | `--bg` / `--background` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-065 | `--bg --exec '<cmd>'` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-066 | `--agent <name>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-067 | `--agents <json\|file>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-068 | `--mcp-config <files\|json…>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-069 | `--strict-mcp-config` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-070 | `--permission-prompt-tool <mcp tool>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-071 | `--permission-prompts host\|none` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-072 | `--settings <file\|json>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-073 | `--setting-sources user,project,local` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-074 | `--plugin-dir <dir\|zip>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-075 | `--plugin-url <url>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-076 | `--bare` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-077 | `--safe-mode` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-078 | `--restricted` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-079 | `--disable-slash-commands` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-080 | `--verbose` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-081 | `-d` / `--debug[=filter]` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-082 | `--debug-file <path>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-083 | `-v` / `--version`, `-h` / `--help` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-084 | `--ax-screen-reader` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-085 | `--autocompact <auto\|tokens>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-086 | `--betas <headers…>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-087 | `--init` / `--init-only` / `--maintenance` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-088 | `--ide` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-089 | `--chrome` / `--no-chrome` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-090 | `--prompt-suggestions` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-091 | `--teammate-mode in-process\|auto\|tmux\|iterm2` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-092 | `--brief` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-093 | `--file file_id:path` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-094 | `--allow-account-switch` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-095 | `--advisor <model>` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-096 | `--cloud`, `--remote`, `--teleport`, `--environment`, `--ref`, `--metadata`, `--correlation-id` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-097 | `--remote-control` / `--rc [name]`, `--remote-control-session-name-prefix` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-098 | `--desktop` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-099 | `--channels`, `--dangerously-load-development-channels` | [cli-reference](https://code.claude.com/docs/en/cli-reference) |
| CC-100 | JSON result object | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-101 | Error flag | [headless](https://code.claude.com/docs/en/headless) |
| CC-102 | Result subtypes | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-103 | `earlier_results` | [headless](https://code.claude.com/docs/en/headless) |
| CC-104 | `system/init` event | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-105 | `assistant` and `user` events | [headless](https://code.claude.com/docs/en/headless) |
| CC-106 | `stream_event` events | [headless](https://code.claude.com/docs/en/headless) |
| CC-107 | `system/api_retry` event | [headless](https://code.claude.com/docs/en/headless) |
| CC-108 | Load-error fields in `init` | [headless](https://code.claude.com/docs/en/headless) |
| CC-109 | `system/plugin_install` events | [headless](https://code.claude.com/docs/en/headless) |
| CC-110 | `permission_denied` events and `permission_denials` | [headless](https://code.claude.com/docs/en/headless) |
| CC-111 | `compact_boundary` and `status` events | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-112 | Task events | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-113 | Hook events | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-114 | `tool_progress` heartbeat | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-115 | Other event types | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-116 | Control protocol over stdin | [agent-sdk/streaming-vs-single-mode](https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode) |
| CC-117 | Print-mode permissions | [headless](https://code.claude.com/docs/en/headless) |
| CC-118 | Background work at exit | [headless](https://code.claude.com/docs/en/headless) |
| CC-119 | Signals | [headless](https://code.claude.com/docs/en/headless) |
| CC-120 | Commands in print mode | [headless](https://code.claude.com/docs/en/headless) |
| CC-121 | Resume across directories | [headless](https://code.claude.com/docs/en/headless) |
| CC-122 | Working directory deleted | [headless](https://code.claude.com/docs/en/headless) |
| CC-123 | Broken settings in print mode | [settings](https://code.claude.com/docs/en/settings) |
| CC-124 | Structured output retries | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-125 | Multiline input | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-126 | Large paste handling | [terminal-config](https://code.claude.com/docs/en/terminal-config) |
| CC-127 | Image paste | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-128 | `@` file mention | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-129 | `@file#5-10` range | [vs-code](https://code.claude.com/docs/en/vs-code) |
| CC-130 | `!` shell mode | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-131 | Shell mode completion | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-132 | `/` command menu | [commands](https://code.claude.com/docs/en/commands) |
| CC-133 | Command completion mid-prompt | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-134 | History recall | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-135 | `Ctrl+R` history search | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-136 | `Esc` interrupts | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-137 | `Esc` `Esc` | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-138 | `Ctrl+C` | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-139 | `Ctrl+D` | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-140 | Message queue | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-141 | Send queued now | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-142 | `Shift+Tab` cycles permission modes | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-143 | `Ctrl+O` transcript viewer | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-144 | Transcript viewer keys | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-145 | `Ctrl+B` backgrounds work | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-146 | `Ctrl+G` / `Ctrl+X Ctrl+E` external editor | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-147 | `Ctrl+S` stash | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-148 | `Ctrl+T` task list | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-149 | `Ctrl+L` redraw | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-150 | `Ctrl+Z` suspend | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-151 | `Option/Alt+P` model, `+T` thinking, `+O` fast mode | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-152 | `Shift+Up/Down` effort | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-153 | Readline editing | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-154 | `Ctrl+X Ctrl+K` | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-155 | Vim mode | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-156 | Vim insert remap | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-157 | Shortcut help | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-158 | Prompt suggestions | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-159 | Session recap | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-160 | `/btw` side questions | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-161 | Diff view | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-162 | Pull request badge | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-163 | Issue links | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-164 | Emoji shortcodes | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-165 | Spell checking | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-166 | Invisible character removal | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-167 | Usage-limit wait | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-168 | Voice dictation | [voice-dictation](https://code.claude.com/docs/en/voice-dictation) |
| CC-169 | Permission prompt keys | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-170 | Fullscreen renderer | [fullscreen](https://code.claude.com/docs/en/fullscreen) |
| CC-171 | Fullscreen mouse and search | [fullscreen](https://code.claude.com/docs/en/fullscreen) |
| CC-172 | Clickable links | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-173 | Terminal setup | [terminal-config](https://code.claude.com/docs/en/terminal-config) |
| CC-174 | Terminal notifications | [terminal-config](https://code.claude.com/docs/en/terminal-config) |
| CC-175 | `/help` | [commands](https://code.claude.com/docs/en/commands) |
| CC-176 | `/clear [name]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-177 | `/compact [instructions]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-178 | `/model [name]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-179 | `/effort [level\|auto\|status\|ultracode]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-180 | `/permissions` | [commands](https://code.claude.com/docs/en/commands) |
| CC-181 | `/plan [open\|text]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-182 | `/config [key=value]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-183 | `/resume [session]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-184 | `/rewind` | [commands](https://code.claude.com/docs/en/commands) |
| CC-185 | `/init` | [commands](https://code.claude.com/docs/en/commands) |
| CC-186 | `/memory` | [commands](https://code.claude.com/docs/en/commands) |
| CC-187 | `/mcp [reconnect\|enable\|disable <name\|all>]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-188 | `/context [all]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-189 | `/usage` | [commands](https://code.claude.com/docs/en/commands) |
| CC-190 | `/status` | [commands](https://code.claude.com/docs/en/commands) |
| CC-191 | `/login`, `/logout` | [commands](https://code.claude.com/docs/en/commands) |
| CC-192 | `/exit` | [commands](https://code.claude.com/docs/en/commands) |
| CC-193 | `/diff` | [commands](https://code.claude.com/docs/en/commands) |
| CC-194 | `/code-review [level] [--fix] [--comment] [target]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-195 | `/security-review` | [commands](https://code.claude.com/docs/en/commands) |
| CC-196 | `/simplify [target]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-197 | `/tasks` | [commands](https://code.claude.com/docs/en/commands) |
| CC-198 | `/add-dir <path>` | [commands](https://code.claude.com/docs/en/commands) |
| CC-199 | `/cd <path>` | [commands](https://code.claude.com/docs/en/commands) |
| CC-200 | `/agents` | [commands](https://code.claude.com/docs/en/commands) |
| CC-201 | `/hooks` | [commands](https://code.claude.com/docs/en/commands) |
| CC-202 | `/skills` | [commands](https://code.claude.com/docs/en/commands) |
| CC-203 | `/plugin [subcommand]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-204 | `/reload-plugins [--force]`, `/reload-skills` | [commands](https://code.claude.com/docs/en/commands) |
| CC-205 | `/statusline [text]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-206 | `/theme` | [commands](https://code.claude.com/docs/en/commands) |
| CC-207 | `/output-style [style]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-208 | `/keybindings` | [commands](https://code.claude.com/docs/en/commands) |
| CC-209 | `/terminal-setup` | [commands](https://code.claude.com/docs/en/commands) |
| CC-210 | `/tui [classic\|fullscreen]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-211 | `/scroll-speed`, `/focus` | [commands](https://code.claude.com/docs/en/commands) |
| CC-212 | `/copy [N]`, `/export [file]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-213 | `/rename [name]`, `/color [name]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-214 | `/branch [name]`, `/fork [prompt]`, `/subtask <task>` | [commands](https://code.claude.com/docs/en/commands) |
| CC-215 | `/background [prompt]`, `/stop` | [commands](https://code.claude.com/docs/en/commands) |
| CC-216 | `/btw [question]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-217 | `/recap` | [commands](https://code.claude.com/docs/en/commands) |
| CC-218 | `/doctor` | [commands](https://code.claude.com/docs/en/commands) |
| CC-219 | `/debug [text]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-220 | `/fast [on\|off]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-221 | `/sandbox` | [commands](https://code.claude.com/docs/en/commands) |
| CC-222 | `/ide` | [commands](https://code.claude.com/docs/en/commands) |
| CC-223 | `/loop [interval] [prompt]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-224 | `/goal [condition\|clear]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-225 | `/workflows`, `/deep-research <q>` | [commands](https://code.claude.com/docs/en/commands) |
| CC-226 | `/batch <instruction>` | [commands](https://code.claude.com/docs/en/commands) |
| CC-227 | `/run`, `/verify`, `/run-skill-generator` | [commands](https://code.claude.com/docs/en/commands) |
| CC-228 | `/ship [level] [pr]`, `/steward [pr]` | [ship-command](https://code.claude.com/docs/en/ship-command) |
| CC-229 | `/autofix-pr` | [commands](https://code.claude.com/docs/en/commands) |
| CC-230 | `/fewer-permission-prompts` | [commands](https://code.claude.com/docs/en/commands) |
| CC-231 | `/update-config <text>` | [commands](https://code.claude.com/docs/en/commands) |
| CC-232 | `/import [codex\|gemini\|cursor]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-233 | `/changelog` | [commands](https://code.claude.com/docs/en/commands) |
| CC-234 | `/feedback`, `/bug` | [commands](https://code.claude.com/docs/en/commands) |
| CC-235 | `/restart` | [commands](https://code.claude.com/docs/en/commands) |
| CC-236 | `/heapdump` | [commands](https://code.claude.com/docs/en/commands) |
| CC-237 | `/insights`, `/skill-doctor`, `/team-onboarding`, `/powerup` | [commands](https://code.claude.com/docs/en/commands) |
| CC-238 | `/list-agents` | [commands](https://code.claude.com/docs/en/commands) |
| CC-239 | `/claude-api <subcommand>` | [commands](https://code.claude.com/docs/en/commands) |
| CC-240 | `/dataviz`, `/workflow-authoring`, `/plugin-authoring` | [commands](https://code.claude.com/docs/en/commands) |
| CC-241 | `/setup-bedrock`, `/setup-vertex` | [commands](https://code.claude.com/docs/en/commands) |
| CC-242 | `/auto-mode-setup`, `/autocompact [size]`, `/notifications` | [commands](https://code.claude.com/docs/en/commands) |
| CC-243 | `/install-github-app` | [commands](https://code.claude.com/docs/en/commands) |
| CC-244 | `/upgrade`, `/usage-credits`, `/rate-limit-options`, `/passes`, `/privacy-settings`, `/access`, `/project`, `/tags` | [commands](https://code.claude.com/docs/en/commands) |
| CC-245 | `/schedule`, `/teleport`, `/remote-control`, `/remote-env`, `/web-setup`, `/big-bets`, `/code-review ultra`, `/ultrareview` | [commands](https://code.claude.com/docs/en/commands) |
| CC-246 | `/artifacts`, `/design`, `/design-sync`, `/slides`, `/whiteboard`, `/motion`, `/artifact-*` | [commands](https://code.claude.com/docs/en/commands) |
| CC-247 | `/desktop`, `/mobile`, `/install-slack-app`, `/chrome`, `/claude-in-chrome`, `/voice` | [commands](https://code.claude.com/docs/en/commands) |
| CC-248 | `/claude-approvals`, `/eval-builder` | [commands](https://code.claude.com/docs/en/commands) |
| CC-249 | `/buddy`, `/radio`, `/stickers` | [commands](https://code.claude.com/docs/en/commands) |
| CC-250 | Bash | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-251 | Bash state | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-252 | Bash output limits | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-253 | Background commands | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-254 | Exit code 1 as success | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-255 | Tool memory cap | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-256 | Read | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-257 | Read images | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-258 | Read PDFs | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-259 | Read notebooks | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-260 | Read refuses binaries | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-261 | Edit | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-262 | Read-before-edit check | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-263 | Encoding safety | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-264 | Write | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-265 | NotebookEdit | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-266 | Glob | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-267 | Grep | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-268 | Shell search default | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-269 | WebFetch | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-270 | web-fetch subagent | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-271 | WebSearch | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-272 | Agent | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-273 | AskUserQuestion | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-274 | Task list tools | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-275 | TodoWrite | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-276 | TaskStop | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-277 | EnterPlanMode / ExitPlanMode | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-278 | EnterWorktree / ExitWorktree | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-279 | Monitor | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-280 | Skill | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-281 | ToolSearch | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-282 | WaitForMcpServers | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-283 | ListMcpResourcesTool / ReadMcpResourceTool | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-284 | ReadMcpResourceDirTool, RefreshMcpTools | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-285 | LSP | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-286 | CronCreate / CronList / CronDelete | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-287 | ScheduleWakeup | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-288 | Workflow | [workflows](https://code.claude.com/docs/en/workflows) |
| CC-289 | SendMessage / ListAgents | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-290 | ReportFindings | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-291 | PowerShell | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-292 | REPL (Code Mode) | [code-mode](https://code.claude.com/docs/en/code-mode) |
| CC-293 | McpEvents, ReadNotifications | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-294 | StructuredOutput | [agent-sdk/typescript](https://code.claude.com/docs/en/agent-sdk/typescript) |
| CC-295 | EndConversation | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-296 | PushNotification | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-297 | Artifact | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-298 | RemoteTrigger | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-299 | SendUserFile, Projects, CodeHost, ShareOnboardingGuide, propose_skills, List/Search/Suggest Connectors, Plugins and Skills | [tools-reference](https://code.claude.com/docs/en/tools-reference) |
| CC-300 | User, project, local and managed files | [settings](https://code.claude.com/docs/en/settings) |
| CC-301 | Precedence | [settings](https://code.claude.com/docs/en/settings) |
| CC-302 | Lists merge | [settings](https://code.claude.com/docs/en/settings) |
| CC-303 | Stricter value wins | [settings](https://code.claude.com/docs/en/settings) |
| CC-304 | Live reload | [settings](https://code.claude.com/docs/en/settings) |
| CC-305 | Local file placement | [settings](https://code.claude.com/docs/en/settings) |
| CC-306 | Broken file handling | [settings](https://code.claude.com/docs/en/settings) |
| CC-307 | JSON schema | [settings](https://code.claude.com/docs/en/settings) |
| CC-308 | `~/.claude.json` | [settings](https://code.claude.com/docs/en/settings) |
| CC-309 | `agent` | [settings-reference](https://code.claude.com/docs/en/settings-reference#agent) |
| CC-310 | `agentPushNotifEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#agentpushnotifenabled) |
| CC-311 | `allowAllClaudeAiMcps` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowallclaudeaimcps) |
| CC-312 | `allowClaudeInChromeWithManagedMcp` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowclaudeinchromewithmanagedmcp) |
| CC-313 | `allowedAdminConsoleOrgUUIDs` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowedadminconsoleorguuids) |
| CC-314 | `allowedChannelPlugins` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowedchannelplugins) |
| CC-315 | `allowedHttpHookUrls` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowedhttphookurls) |
| CC-316 | `allowedMcpServers` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowedmcpservers) |
| CC-317 | `allowedProviders` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowedproviders) |
| CC-318 | `allowManagedHooksOnly` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowmanagedhooksonly) |
| CC-319 | `allowManagedMcpServersOnly` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowmanagedmcpserversonly) |
| CC-320 | `allowManagedPermissionRulesOnly` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowmanagedpermissionrulesonly) |
| CC-321 | `allowMobileSimulatorToolsOutsideSandbox` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allowmobilesimulatortoolsoutsidesandbox) |
| CC-322 | `allowNestedModelAccessUnderForceLogin` | [settings-reference](https://code.claude.com/docs/en/settings-reference#allownestedmodelaccessunderforcelogin) |
| CC-323 | `alwaysThinkingEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#alwaysthinkingenabled) |
| CC-324 | `apiKeyHelper` | [settings-reference](https://code.claude.com/docs/en/settings-reference#apikeyhelper) |
| CC-325 | `askUserQuestionTimeout` | [settings-reference](https://code.claude.com/docs/en/settings-reference#askuserquestiontimeout) |
| CC-326 | `appendPlugins` | [settings-reference](https://code.claude.com/docs/en/settings-reference#appendplugins) |
| CC-327 | `attribution` | [settings-reference](https://code.claude.com/docs/en/settings-reference#attribution) |
| CC-328 | `attribution.commit` | [settings-reference](https://code.claude.com/docs/en/settings-reference#attribution-commit) |
| CC-329 | `attribution.pr` | [settings-reference](https://code.claude.com/docs/en/settings-reference#attribution-pr) |
| CC-330 | `attribution.sessionUrl` | [settings-reference](https://code.claude.com/docs/en/settings-reference#attribution-sessionurl) |
| CC-331 | `attributionProject` | [settings-reference](https://code.claude.com/docs/en/settings-reference#attributionproject) |
| CC-332 | `attributionProjectPolicy` | [settings-reference](https://code.claude.com/docs/en/settings-reference#attributionprojectpolicy) |
| CC-333 | `autoCompactEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#autocompactenabled) |
| CC-334 | `autoCompactWindow` | [settings-reference](https://code.claude.com/docs/en/settings-reference#autocompactwindow) |
| CC-335 | `autoConnectIde` | [settings-reference](https://code.claude.com/docs/en/settings-reference#autoconnectide) |
| CC-336 | `autoContinueAtUsageLimit` | [settings-reference](https://code.claude.com/docs/en/settings-reference#autocontinueatusagelimit) |
| CC-337 | `autoInstallIdeExtension` | [settings-reference](https://code.claude.com/docs/en/settings-reference#autoinstallideextension) |
| CC-338 | `autoMemoryDirectory` | [settings-reference](https://code.claude.com/docs/en/settings-reference#automemorydirectory) |
| CC-339 | `autoMemoryEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#automemoryenabled) |
| CC-340 | `autoMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#automode) |
| CC-341 | `autoMode.classifyAllShell` | [settings-reference](https://code.claude.com/docs/en/settings-reference#automode-classifyallshell) |
| CC-342 | `autoScrollEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#autoscrollenabled) |
| CC-343 | `autoUpdatesChannel` | [settings-reference](https://code.claude.com/docs/en/settings-reference#autoupdateschannel) |
| CC-344 | `availableModels` | [settings-reference](https://code.claude.com/docs/en/settings-reference#availablemodels) |
| CC-345 | `availableModelsMatch` | [settings-reference](https://code.claude.com/docs/en/settings-reference#availablemodelsmatch) |
| CC-346 | `awaySummaryEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#awaysummaryenabled) |
| CC-347 | `awsAuthRefresh` | [settings-reference](https://code.claude.com/docs/en/settings-reference#awsauthrefresh) |
| CC-348 | `awsCredentialExport` | [settings-reference](https://code.claude.com/docs/en/settings-reference#awscredentialexport) |
| CC-349 | `axScreenReader` | [settings-reference](https://code.claude.com/docs/en/settings-reference#axscreenreader) |
| CC-350 | `bashEditDiffEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#basheditdiffenabled) |
| CC-351 | `bashOutputMaxChars` | [settings-reference](https://code.claude.com/docs/en/settings-reference#bashoutputmaxchars) |
| CC-352 | `blockedMarketplaces` | [settings-reference](https://code.claude.com/docs/en/settings-reference#blockedmarketplaces) |
| CC-353 | `browserExternalPageTools` | [settings-reference](https://code.claude.com/docs/en/settings-reference#browserexternalpagetools) |
| CC-354 | `channelsEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#channelsenabled) |
| CC-355 | `claudeInChromeDefaultEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#claudeinchromedefaultenabled) |
| CC-356 | `claudeMd` | [settings-reference](https://code.claude.com/docs/en/settings-reference#claudemd) |
| CC-357 | `claudeMdExcludes` | [settings-reference](https://code.claude.com/docs/en/settings-reference#claudemdexcludes) |
| CC-358 | `cleanupPeriodDays` | [settings-reference](https://code.claude.com/docs/en/settings-reference#cleanupperioddays) |
| CC-359 | `companyAnnouncements` | [settings-reference](https://code.claude.com/docs/en/settings-reference#companyannouncements) |
| CC-360 | `copyFullResponse` | [settings-reference](https://code.claude.com/docs/en/settings-reference#copyfullresponse) |
| CC-361 | `copyOnSelect` | [settings-reference](https://code.claude.com/docs/en/settings-reference#copyonselect) |
| CC-362 | `crossSessionInbound` | [settings-reference](https://code.claude.com/docs/en/settings-reference#crosssessioninbound) |
| CC-363 | `customHeadersHelper` | [settings-reference](https://code.claude.com/docs/en/settings-reference#customheadershelper) |
| CC-364 | `defaultShell` | [settings-reference](https://code.claude.com/docs/en/settings-reference#defaultshell) |
| CC-365 | `defaultToAgentsView` | [settings-reference](https://code.claude.com/docs/en/settings-reference#defaulttoagentsview) |
| CC-366 | `deniedMcpServers` | [settings-reference](https://code.claude.com/docs/en/settings-reference#deniedmcpservers) |
| CC-367 | `deniedModels` | [settings-reference](https://code.claude.com/docs/en/settings-reference#deniedmodels) |
| CC-368 | `desktopMcpServersListScope` | [settings-reference](https://code.claude.com/docs/en/settings-reference#desktopmcpserverslistscope) |
| CC-369 | `desktopSessionCleanupPeriodDays` | [settings-reference](https://code.claude.com/docs/en/settings-reference#desktopsessioncleanupperioddays) |
| CC-370 | `dialogExpiry` | [settings-reference](https://code.claude.com/docs/en/settings-reference#dialogexpiry) |
| CC-371 | `diffTool` | [settings-reference](https://code.claude.com/docs/en/settings-reference#difftool) |
| CC-372 | `disableAgentView` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableagentview) |
| CC-373 | `disableAllHooks` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableallhooks) |
| CC-374 | `disableAutoMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableautomode) |
| CC-375 | `disableBrowserExternalNavigation` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disablebrowserexternalnavigation) |
| CC-376 | `disableBundledSkills` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disablebundledskills) |
| CC-377 | `disableClaudeAiConnectors` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableclaudeaiconnectors) |
| CC-378 | `disableCommandPluginSources` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disablecommandpluginsources) |
| CC-379 | `disableDeepLinkRegistration` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disabledeeplinkregistration) |
| CC-380 | `disableDesktopLocalSessions` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disabledesktoplocalsessions) |
| CC-381 | `disableDirectMcpSkills` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disabledirectmcpskills) |
| CC-382 | `disabledMcpjsonServers` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disabledmcpjsonservers) |
| CC-383 | `disableMobileSimulatorTools` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disablemobilesimulatortools) |
| CC-384 | `disableRemoteControl` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableremotecontrol) |
| CC-385 | `disableRemotePreviewScripts` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableremotepreviewscripts) |
| CC-386 | `disableSideloadFlags` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disablesideloadflags) |
| CC-387 | `disableSkillShellExecution` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableskillshellexecution) |
| CC-388 | `disableWindowsBashCommandSplit` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disablewindowsbashcommandsplit) |
| CC-389 | `disableWorkflows` | [settings-reference](https://code.claude.com/docs/en/settings-reference#disableworkflows) |
| CC-390 | `editorMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#editormode) |
| CC-391 | `effortLevel` | [settings-reference](https://code.claude.com/docs/en/settings-reference#effortlevel) |
| CC-392 | `emojiCompletionEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#emojicompletionenabled) |
| CC-393 | `enableAllProjectMcpServers` | [settings-reference](https://code.claude.com/docs/en/settings-reference#enableallprojectmcpservers) |
| CC-394 | `enableArtifact` | [settings-reference](https://code.claude.com/docs/en/settings-reference#enableartifact) |
| CC-395 | `enabledMcpjsonServers` | [settings-reference](https://code.claude.com/docs/en/settings-reference#enabledmcpjsonservers) |
| CC-396 | `enabledPlugins` | [settings-reference](https://code.claude.com/docs/en/settings-reference#enabledplugins) |
| CC-397 | `enableWorkflows` | [settings-reference](https://code.claude.com/docs/en/settings-reference#enableworkflows) |
| CC-398 | `enforceAnthropicSignIn` | [settings-reference](https://code.claude.com/docs/en/settings-reference#enforceanthropicsignin) |
| CC-399 | `enforceAvailableModels` | [settings-reference](https://code.claude.com/docs/en/settings-reference#enforceavailablemodels) |
| CC-400 | `env` | [settings-reference](https://code.claude.com/docs/en/settings-reference#env) |
| CC-401 | `externalEditorContext` | [settings-reference](https://code.claude.com/docs/en/settings-reference#externaleditorcontext) |
| CC-402 | `extraKnownMarketplaces` | [settings-reference](https://code.claude.com/docs/en/settings-reference#extraknownmarketplaces) |
| CC-403 | `fallbackModel` | [settings-reference](https://code.claude.com/docs/en/settings-reference#fallbackmodel) |
| CC-404 | `fastMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#fastmode) |
| CC-405 | `fastModePerSessionOptIn` | [settings-reference](https://code.claude.com/docs/en/settings-reference#fastmodepersessionoptin) |
| CC-406 | `feedbackSurveyRate` | [settings-reference](https://code.claude.com/docs/en/settings-reference#feedbacksurveyrate) |
| CC-407 | `fileCheckpointingEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#filecheckpointingenabled) |
| CC-408 | `fileSuggestion` | [settings-reference](https://code.claude.com/docs/en/settings-reference#filesuggestion) |
| CC-409 | `footerLinksRegexes` | [settings-reference](https://code.claude.com/docs/en/settings-reference#footerlinksregexes) |
| CC-410 | `forceLoginGatewayUrl` | [settings-reference](https://code.claude.com/docs/en/settings-reference#forcelogingatewayurl) |
| CC-411 | `forceLoginMethod` | [settings-reference](https://code.claude.com/docs/en/settings-reference#forceloginmethod) |
| CC-412 | `forceLoginOrgUUID` | [settings-reference](https://code.claude.com/docs/en/settings-reference#forceloginorguuid) |
| CC-413 | `forceRemoteSettingsRefresh` | [settings-reference](https://code.claude.com/docs/en/settings-reference#forceremotesettingsrefresh) |
| CC-414 | `gatewayInternalNetworks` | [settings-reference](https://code.claude.com/docs/en/settings-reference#gatewayinternalnetworks) |
| CC-415 | `gcpAuthRefresh` | [settings-reference](https://code.claude.com/docs/en/settings-reference#gcpauthrefresh) |
| CC-416 | `hooks` | [settings-reference](https://code.claude.com/docs/en/settings-reference#hooks) |
| CC-417 | `httpHookAllowedEnvVars` | [settings-reference](https://code.claude.com/docs/en/settings-reference#httphookallowedenvvars) |
| CC-418 | `idleCompaction` | [settings-reference](https://code.claude.com/docs/en/settings-reference#idlecompaction) |
| CC-419 | `includeGitInstructions` | [settings-reference](https://code.claude.com/docs/en/settings-reference#includegitinstructions) |
| CC-420 | `inferenceIdpOidc` | [settings-reference](https://code.claude.com/docs/en/settings-reference#inferenceidpoidc) |
| CC-421 | `inputNeededNotifEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#inputneedednotifenabled) |
| CC-422 | `isolatePeerMachines` | [settings-reference](https://code.claude.com/docs/en/settings-reference#isolatepeermachines) |
| CC-423 | `language` | [settings-reference](https://code.claude.com/docs/en/settings-reference#language) |
| CC-424 | `leftArrowOpensAgents` | [settings-reference](https://code.claude.com/docs/en/settings-reference#leftarrowopensagents) |
| CC-425 | `managedMcpServers` | [settings-reference](https://code.claude.com/docs/en/settings-reference#managedmcpservers) |
| CC-426 | `managedSourcesBehavior` | [settings-reference](https://code.claude.com/docs/en/settings-reference#managedsourcesbehavior) |
| CC-427 | `maxEffortLevel` | [settings-reference](https://code.claude.com/docs/en/settings-reference#maxeffortlevel) |
| CC-428 | `maxProseWidth` | [settings-reference](https://code.claude.com/docs/en/settings-reference#maxprosewidth) |
| CC-429 | `minimumVersion` | [settings-reference](https://code.claude.com/docs/en/settings-reference#minimumversion) |
| CC-430 | `model` | [settings-reference](https://code.claude.com/docs/en/settings-reference#model) |
| CC-431 | `modelOverrides` | [settings-reference](https://code.claude.com/docs/en/settings-reference#modeloverrides) |
| CC-432 | `modelPicker` | [settings-reference](https://code.claude.com/docs/en/settings-reference#modelpicker) |
| CC-433 | `modelPricing` | [settings-reference](https://code.claude.com/docs/en/settings-reference#modelpricing) |
| CC-434 | `modelSettings` | [settings-reference](https://code.claude.com/docs/en/settings-reference#modelsettings) |
| CC-435 | `otelHeadersHelper` | [settings-reference](https://code.claude.com/docs/en/settings-reference#otelheadershelper) |
| CC-436 | `outputStyle` | [settings-reference](https://code.claude.com/docs/en/settings-reference#outputstyle) |
| CC-437 | `parentSettingsBehavior` | [settings-reference](https://code.claude.com/docs/en/settings-reference#parentsettingsbehavior) |
| CC-438 | `permissions` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions) |
| CC-439 | `permissions.additionalDirectories` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-additionaldirectories) |
| CC-440 | `permissions.allow` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-allow) |
| CC-441 | `permissions.ask` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-ask) |
| CC-442 | `permissions.blockReadsOutsideWorkingDirectories` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-blockreadsoutsideworkingdirectories) |
| CC-443 | `permissions.blockWritesOutsideWorkingDirectories` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-blockwritesoutsideworkingdirectories) |
| CC-444 | `permissions.defaultMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-defaultmode) |
| CC-445 | `permissions.deny` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-deny) |
| CC-446 | `permissions.denyInsteadOfPrompting` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-denyinsteadofprompting) |
| CC-447 | `permissions.disableBypassPermissionsMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#permissions-disablebypasspermissionsmode) |
| CC-448 | `plansDirectory` | [settings-reference](https://code.claude.com/docs/en/settings-reference#plansdirectory) |
| CC-449 | `pluginConfigs` | [settings-reference](https://code.claude.com/docs/en/settings-reference#pluginconfigs) |
| CC-450 | `pluginSuggestionMarketplaces` | [settings-reference](https://code.claude.com/docs/en/settings-reference#pluginsuggestionmarketplaces) |
| CC-451 | `pluginTrustMessage` | [settings-reference](https://code.claude.com/docs/en/settings-reference#plugintrustmessage) |
| CC-452 | `policyHelper` | [settings-reference](https://code.claude.com/docs/en/settings-reference#policyhelper) |
| CC-453 | `policyHelper.path` | [settings-reference](https://code.claude.com/docs/en/settings-reference#policyhelper-path) |
| CC-454 | `policyHelper.refreshIntervalMs` | [settings-reference](https://code.claude.com/docs/en/settings-reference#policyhelper-refreshintervalms) |
| CC-455 | `policyHelper.timeoutMs` | [settings-reference](https://code.claude.com/docs/en/settings-reference#policyhelper-timeoutms) |
| CC-456 | `precomputeCompactionEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#precomputecompactionenabled) |
| CC-457 | `preferredNotifChannel` | [settings-reference](https://code.claude.com/docs/en/settings-reference#preferrednotifchannel) |
| CC-458 | `prefersReducedMotion` | [settings-reference](https://code.claude.com/docs/en/settings-reference#prefersreducedmotion) |
| CC-459 | `prependPlugins` | [settings-reference](https://code.claude.com/docs/en/settings-reference#prependplugins) |
| CC-460 | `processWrapper` | [settings-reference](https://code.claude.com/docs/en/settings-reference#processwrapper) |
| CC-461 | `promptCacheTtl` | [settings-reference](https://code.claude.com/docs/en/settings-reference#promptcachettl) |
| CC-462 | `promptSuggestionEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#promptsuggestionenabled) |
| CC-463 | `prStatusFooterEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#prstatusfooterenabled) |
| CC-464 | `prUrlTemplate` | [settings-reference](https://code.claude.com/docs/en/settings-reference#prurltemplate) |
| CC-465 | `remote.defaultEnvironmentId` | [settings-reference](https://code.claude.com/docs/en/settings-reference#remote-defaultenvironmentid) |
| CC-466 | `remoteControlAtStartup` | [settings-reference](https://code.claude.com/docs/en/settings-reference#remotecontrolatstartup) |
| CC-467 | `requiredMaximumVersion` | [settings-reference](https://code.claude.com/docs/en/settings-reference#requiredmaximumversion) |
| CC-468 | `requiredMinimumVersion` | [settings-reference](https://code.claude.com/docs/en/settings-reference#requiredminimumversion) |
| CC-469 | `respectGitignore` | [settings-reference](https://code.claude.com/docs/en/settings-reference#respectgitignore) |
| CC-470 | `respondToBashCommands` | [settings-reference](https://code.claude.com/docs/en/settings-reference#respondtobashcommands) |
| CC-471 | `sandbox` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox) |
| CC-472 | `sandbox.allowAppleEvents` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-allowappleevents) |
| CC-473 | `sandbox.allowNestedUserNamespaces` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-allownestedusernamespaces) |
| CC-474 | `sandbox.allowNewRepositories` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-allownewrepositories) |
| CC-475 | `sandbox.allowUnsandboxedCommands` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-allowunsandboxedcommands) |
| CC-476 | `sandbox.autoAllowBashIfSandboxed` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-autoallowbashifsandboxed) |
| CC-477 | `sandbox.bwrapPath` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-bwrappath) |
| CC-478 | `sandbox.credentials` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-credentials) |
| CC-479 | `sandbox.credentials.allowPlaintextInject` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-credentials-allowplaintextinject) |
| CC-480 | `sandbox.credentials.awsPairs` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-credentials-awspairs) |
| CC-481 | `sandbox.credentials.envVars` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-credentials-envvars) |
| CC-482 | `sandbox.credentials.files` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-credentials-files) |
| CC-483 | `sandbox.credentials.preset` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-credentials-preset) |
| CC-484 | `sandbox.credentials.sigv4` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-credentials-sigv4) |
| CC-485 | `sandbox.enabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-enabled) |
| CC-486 | `sandbox.enableWeakerNestedSandbox` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-enableweakernestedsandbox) |
| CC-487 | `sandbox.enableWeakerNetworkIsolation` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-enableweakernetworkisolation) |
| CC-488 | `sandbox.excludedCommands` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-excludedcommands) |
| CC-489 | `sandbox.failIfUnavailable` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-failifunavailable) |
| CC-490 | `sandbox.filesystem` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem) |
| CC-491 | `sandbox.filesystem.allowManagedReadPathsOnly` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem-allowmanagedreadpathsonly) |
| CC-492 | `sandbox.filesystem.allowRead` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem-allowread) |
| CC-493 | `sandbox.filesystem.allowWrite` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem-allowwrite) |
| CC-494 | `sandbox.filesystem.ask` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem-ask) |
| CC-495 | `sandbox.filesystem.denyRead` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem-denyread) |
| CC-496 | `sandbox.filesystem.denyWrite` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem-denywrite) |
| CC-497 | `sandbox.filesystem.disabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-filesystem-disabled) |
| CC-498 | `sandbox.ignoreViolations` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-ignoreviolations) |
| CC-499 | `sandbox.network` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network) |
| CC-500 | `sandbox.network.allowAllUnixSockets` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-allowallunixsockets) |
| CC-501 | `sandbox.network.allowedDomains` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-alloweddomains) |
| CC-502 | `sandbox.network.allowLocalBinding` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-allowlocalbinding) |
| CC-503 | `sandbox.network.allowMachLookup` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-allowmachlookup) |
| CC-504 | `sandbox.network.allowManagedDomainsOnly` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-allowmanageddomainsonly) |
| CC-505 | `sandbox.network.allowUnixSockets` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-allowunixsockets) |
| CC-506 | `sandbox.network.deniedDomains` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-denieddomains) |
| CC-507 | `sandbox.network.httpProxyPort` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-httpproxyport) |
| CC-508 | `sandbox.network.socksProxyPort` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-socksproxyport) |
| CC-509 | `sandbox.network.strictAllowlist` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-strictallowlist) |
| CC-510 | `sandbox.network.tlsTerminate` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-network-tlsterminate) |
| CC-511 | `sandbox.ripgrep` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-ripgrep) |
| CC-512 | `sandbox.socatPath` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sandbox-socatpath) |
| CC-513 | `showClearContextOnPlanAccept` | [settings-reference](https://code.claude.com/docs/en/settings-reference#showclearcontextonplanaccept) |
| CC-514 | `showNotificationPreviews` | [settings-reference](https://code.claude.com/docs/en/settings-reference#shownotificationpreviews) |
| CC-515 | `showThinkingSummaries` | [settings-reference](https://code.claude.com/docs/en/settings-reference#showthinkingsummaries) |
| CC-516 | `showTurnDuration` | [settings-reference](https://code.claude.com/docs/en/settings-reference#showturnduration) |
| CC-517 | `skillListingBudgetFraction` | [settings-reference](https://code.claude.com/docs/en/settings-reference#skilllistingbudgetfraction) |
| CC-518 | `skillListingMaxDescChars` | [settings-reference](https://code.claude.com/docs/en/settings-reference#skilllistingmaxdescchars) |
| CC-519 | `skillOverrides` | [settings-reference](https://code.claude.com/docs/en/settings-reference#skilloverrides) |
| CC-520 | `skipDangerousModePermissionPrompt` | [settings-reference](https://code.claude.com/docs/en/settings-reference#skipdangerousmodepermissionprompt) |
| CC-521 | `skipWebFetchPreflight` | [settings-reference](https://code.claude.com/docs/en/settings-reference#skipwebfetchpreflight) |
| CC-522 | `spellcheck` | [settings-reference](https://code.claude.com/docs/en/settings-reference#spellcheck) |
| CC-523 | `spinnerTipsEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#spinnertipsenabled) |
| CC-524 | `spinnerTipsOverride` | [settings-reference](https://code.claude.com/docs/en/settings-reference#spinnertipsoverride) |
| CC-525 | `spinnerVerbs` | [settings-reference](https://code.claude.com/docs/en/settings-reference#spinnerverbs) |
| CC-526 | `sshConfigs` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sshconfigs) |
| CC-527 | `sshHostAllowlist` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sshhostallowlist) |
| CC-528 | `sshHostCommands` | [settings-reference](https://code.claude.com/docs/en/settings-reference#sshhostcommands) |
| CC-529 | `statusLine` | [settings-reference](https://code.claude.com/docs/en/settings-reference#statusline) |
| CC-530 | `strictKnownMarketplaces` | [settings-reference](https://code.claude.com/docs/en/settings-reference#strictknownmarketplaces) |
| CC-531 | `strictPluginOnlyCustomization` | [settings-reference](https://code.claude.com/docs/en/settings-reference#strictpluginonlycustomization) |
| CC-532 | `strictPluginOnlyCustomization.agents` | [settings-reference](https://code.claude.com/docs/en/settings-reference#strictpluginonlycustomization-agents) |
| CC-533 | `strictPluginOnlyCustomization.hooks` | [settings-reference](https://code.claude.com/docs/en/settings-reference#strictpluginonlycustomization-hooks) |
| CC-534 | `strictPluginOnlyCustomization.mcp` | [settings-reference](https://code.claude.com/docs/en/settings-reference#strictpluginonlycustomization-mcp) |
| CC-535 | `strictPluginOnlyCustomization.skills` | [settings-reference](https://code.claude.com/docs/en/settings-reference#strictpluginonlycustomization-skills) |
| CC-536 | `subagentPromptCacheTtl` | [settings-reference](https://code.claude.com/docs/en/settings-reference#subagentpromptcachettl) |
| CC-537 | `switchModelsOnFlag` | [settings-reference](https://code.claude.com/docs/en/settings-reference#switchmodelsonflag) |
| CC-538 | `syncClaudeAiPlugins` | [settings-reference](https://code.claude.com/docs/en/settings-reference#syncclaudeaiplugins) |
| CC-539 | `syncClaudeAiSkills` | [settings-reference](https://code.claude.com/docs/en/settings-reference#syncclaudeaiskills) |
| CC-540 | `syntaxHighlightingDisabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#syntaxhighlightingdisabled) |
| CC-541 | `teammateMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#teammatemode) |
| CC-542 | `terminalProgressBarEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#terminalprogressbarenabled) |
| CC-543 | `terminalTitleFromRename` | [settings-reference](https://code.claude.com/docs/en/settings-reference#terminaltitlefromrename) |
| CC-544 | `theme` | [settings-reference](https://code.claude.com/docs/en/settings-reference#theme) |
| CC-545 | `timeFormat` | [settings-reference](https://code.claude.com/docs/en/settings-reference#timeformat) |
| CC-546 | `timeZone` | [settings-reference](https://code.claude.com/docs/en/settings-reference#timezone) |
| CC-547 | `tui` | [settings-reference](https://code.claude.com/docs/en/settings-reference#tui) |
| CC-548 | `ultracode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#ultracode) |
| CC-549 | `useAutoModeDuringPlan` | [settings-reference](https://code.claude.com/docs/en/settings-reference#useautomodeduringplan) |
| CC-550 | `verbose` | [settings-reference](https://code.claude.com/docs/en/settings-reference#verbose) |
| CC-551 | `viewMode` | [settings-reference](https://code.claude.com/docs/en/settings-reference#viewmode) |
| CC-552 | `vimInsertModeRemaps` | [settings-reference](https://code.claude.com/docs/en/settings-reference#viminsertmoderemaps) |
| CC-553 | `voice` | [settings-reference](https://code.claude.com/docs/en/settings-reference#voice) |
| CC-554 | `voiceEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#voiceenabled) |
| CC-555 | `wheelScrollAccelerationEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#wheelscrollaccelerationenabled) |
| CC-556 | `workflowKeywordTriggerEnabled` | [settings-reference](https://code.claude.com/docs/en/settings-reference#workflowkeywordtriggerenabled) |
| CC-557 | `workflowSizeGuideline` | [settings-reference](https://code.claude.com/docs/en/settings-reference#workflowsizeguideline) |
| CC-558 | `worktree` | [settings-reference](https://code.claude.com/docs/en/settings-reference#worktree) |
| CC-559 | `worktree.baseRef` | [settings-reference](https://code.claude.com/docs/en/settings-reference#worktree-baseref) |
| CC-560 | `worktree.bgIsolation` | [settings-reference](https://code.claude.com/docs/en/settings-reference#worktree-bgisolation) |
| CC-561 | `worktree.location` | [settings-reference](https://code.claude.com/docs/en/settings-reference#worktree-location) |
| CC-562 | `worktree.sparsePaths` | [settings-reference](https://code.claude.com/docs/en/settings-reference#worktree-sparsepaths) |
| CC-563 | `worktree.symlinkDirectories` | [settings-reference](https://code.claude.com/docs/en/settings-reference#worktree-symlinkdirectories) |
| CC-564 | `wslInheritsWindowsSettings` | [settings-reference](https://code.claude.com/docs/en/settings-reference#wslinheritswindowssettings) |
| CC-565 | Starting mode | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-566 | Manual mode (`default`) | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-567 | `acceptEdits` mode | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-568 | `plan` mode | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-569 | Plan approval | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-570 | Broad allow rules dropped in auto mode | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-571 | Conversation boundaries | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-572 | Plan sidebar | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-573 | Plan files | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-574 | `auto` mode | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-575 | `dontAsk` mode | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-576 | `bypassPermissions` mode | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-577 | Critical removal guard | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-578 | Protected paths | [permission-modes](https://code.claude.com/docs/en/permission-modes) |
| CC-579 | Evaluation order | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-580 | Rules merge across files | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-581 | Rule syntax | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-582 | Bash wildcards | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-583 | Compound commands | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-584 | Wrapper stripping | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-585 | Exec wrappers and `find` actions | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-586 | Read-only command set | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-587 | Redirect checks | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-588 | Unparseable commands | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-589 | Read and Edit path rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-590 | Edit implies Read; Read deny blocks writes | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-591 | `!` negation | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-592 | Symlink checks | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-593 | WebFetch domain rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-594 | MCP rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-595 | Agent and Skill rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-596 | Parameter rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-597 | Tool-name globs | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-598 | `Cd` rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-599 | PowerShell rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-600 | "Don't ask again" | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-601 | `/permissions` dialog | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-602 | Workspace trust | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-603 | Working directories | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-604 | Hooks versus rules | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-605 | Network path guard | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-606 | Auto mode configuration | [auto-mode-config](https://code.claude.com/docs/en/auto-mode-config) |
| CC-607 | Denial review | [auto-mode-config](https://code.claude.com/docs/en/auto-mode-config) |
| CC-608 | `/auto-mode-setup` | [auto-mode-config](https://code.claude.com/docs/en/auto-mode-config) |
| CC-609 | Recently blocked tab | [auto-mode-config](https://code.claude.com/docs/en/auto-mode-config) |
| CC-610 | Hook configuration | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-611 | Matchers | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-612 | `if` condition | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-613 | `command` hook | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-614 | `http` hook | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-615 | `prompt` hook | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-616 | `agent` hook | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-617 | `mcp_tool` hook | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-618 | Exit codes | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-619 | Common input fields | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-620 | Common output fields | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-621 | `additionalContext` | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-622 | Timeouts | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-623 | `onFailure: "block"` | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-624 | Async hooks | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-625 | Path placeholders and variables | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-626 | `/hooks` viewer | [commands](https://code.claude.com/docs/en/commands) |
| CC-627 | Turn hooks off | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-628 | Live reload | [settings](https://code.claude.com/docs/en/settings) |
| CC-629 | PreToolUse | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-630 | PostToolUse | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-631 | PostToolUseFailure | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-632 | PostToolBatch | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-633 | PermissionRequest | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-634 | PermissionDenied | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-635 | UserPromptSubmit | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-636 | UserPromptExpansion | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-637 | PreSkillShellCommand | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-638 | SessionStart | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-639 | SessionEnd | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-640 | Setup | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-641 | Stop | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-642 | StopFailure | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-643 | Interrupt | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-644 | SubagentStart / SubagentStop | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-645 | Notification | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-646 | PreCompact / PostCompact | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-647 | PreModelSwitch / PostModelSwitch | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-648 | ConfigChange | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-649 | CwdChanged, DirectoryAdded | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-650 | FileChanged | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-651 | InstructionsLoaded | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-652 | WorktreeCreate / WorktreeRemove | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-653 | TaskCreated / TaskCompleted | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-654 | TeammateIdle | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-655 | Elicitation / ElicitationResult | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-656 | MessageDisplay | [hooks](https://code.claude.com/docs/en/hooks) |
| CC-657 | SKILL.md skills | [skills](https://code.claude.com/docs/en/skills) |
| CC-658 | Skill locations and precedence | [skills](https://code.claude.com/docs/en/skills) |
| CC-659 | Automatic use | [skills](https://code.claude.com/docs/en/skills) |
| CC-660 | Custom commands | [skills](https://code.claude.com/docs/en/skills) |
| CC-661 | Arguments | [skills](https://code.claude.com/docs/en/skills) |
| CC-662 | Shell injection | [skills](https://code.claude.com/docs/en/skills) |
| CC-663 | File references | [skills](https://code.claude.com/docs/en/skills) |
| CC-664 | Path substitutions | [skills](https://code.claude.com/docs/en/skills) |
| CC-665 | Supporting files | [skills](https://code.claude.com/docs/en/skills) |
| CC-666 | `name`, `description`, `when_to_use`, `argument-hint` | [skills](https://code.claude.com/docs/en/skills) |
| CC-667 | `disable-model-invocation`, `user-invocable` | [skills](https://code.claude.com/docs/en/skills) |
| CC-668 | `allowed-tools`, `disallowed-tools` | [skills](https://code.claude.com/docs/en/skills) |
| CC-669 | `model`, `effort` | [skills](https://code.claude.com/docs/en/skills) |
| CC-670 | `context: fork`, `agent`, `background` | [skills](https://code.claude.com/docs/en/skills) |
| CC-671 | `hooks` (with `once`) | [skills](https://code.claude.com/docs/en/skills) |
| CC-672 | `paths` | [skills](https://code.claude.com/docs/en/skills) |
| CC-673 | `shell: powershell` | [skills](https://code.claude.com/docs/en/skills) |
| CC-674 | Nested skills in monorepos | [skills](https://code.claude.com/docs/en/skills) |
| CC-675 | Live reload | [skills](https://code.claude.com/docs/en/skills) |
| CC-676 | `/skills` menu | [skills](https://code.claude.com/docs/en/skills) |
| CC-677 | `skillOverrides` | [skills](https://code.claude.com/docs/en/skills) |
| CC-678 | Skill permission rules | [skills](https://code.claude.com/docs/en/skills) |
| CC-679 | Stacked skills | [commands](https://code.claude.com/docs/en/commands) |
| CC-680 | Checks before commit | [skills](https://code.claude.com/docs/en/skills) |
| CC-681 | Skills from MCP servers | [skills](https://code.claude.com/docs/en/skills) |
| CC-682 | Skills synced from claude.ai | [skills](https://code.claude.com/docs/en/skills) |
| CC-683 | `/skill-doctor` | [skills](https://code.claude.com/docs/en/skills) |
| CC-684 | Survives compaction | [context-window](https://code.claude.com/docs/en/context-window) |
| CC-685 | Subagent files | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-686 | Precedence | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-687 | Built-in Explore, Plan, general-purpose | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-688 | Helper agents | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-689 | Separate context | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-690 | Ways to call | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-691 | `tools`, `disallowedTools` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-692 | `model` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-693 | `permissionMode` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-694 | `maxTurns`, `effort`, `autoCompactWindow` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-695 | `skills` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-696 | `mcpServers` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-697 | `hooks` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-698 | `memory: user\|project\|local` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-699 | `isolation: worktree` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-700 | `background`, `omitClaudeMd`, `color`, `initialPrompt`, `experimental.cacheTtl` | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-701 | Background by default | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-702 | Parallel subagents | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-703 | Nested subagents | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-704 | Resume a subagent | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-705 | Subagent panel | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-706 | Forks | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-707 | Report scanning | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-708 | Fallback in subagents | [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| CC-709 | Agent teams | [agent-teams](https://code.claude.com/docs/en/agent-teams) |
| CC-710 | Team task list and mailbox | [agent-teams](https://code.claude.com/docs/en/agent-teams) |
| CC-711 | Team display modes | [agent-teams](https://code.claude.com/docs/en/agent-teams) |
| CC-712 | Plan approval and shutdown for teammates | [agent-teams](https://code.claude.com/docs/en/agent-teams) |
| CC-713 | CLAUDE.md loading | [memory](https://code.claude.com/docs/en/memory) |
| CC-714 | User memory | [memory](https://code.claude.com/docs/en/memory) |
| CC-715 | `CLAUDE.local.md` | [memory](https://code.claude.com/docs/en/memory) |
| CC-716 | Subfolder files on demand | [memory](https://code.claude.com/docs/en/memory) |
| CC-717 | `@path` imports | [memory](https://code.claude.com/docs/en/memory) |
| CC-718 | AGENTS.md | [memory](https://code.claude.com/docs/en/memory) |
| CC-719 | `.claude/rules/*.md` | [memory](https://code.claude.com/docs/en/memory) |
| CC-720 | `claudeMdExcludes` | [memory](https://code.claude.com/docs/en/memory) |
| CC-721 | Comments stripped | [memory](https://code.claude.com/docs/en/memory) |
| CC-722 | Size limits | [memory](https://code.claude.com/docs/en/memory) |
| CC-723 | Managed CLAUDE.md | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-724 | `/init` | [memory](https://code.claude.com/docs/en/memory) |
| CC-725 | `/memory` | [memory](https://code.claude.com/docs/en/memory) |
| CC-726 | Auto memory | [memory](https://code.claude.com/docs/en/memory) |
| CC-727 | Auto memory recall | [memory](https://code.claude.com/docs/en/memory) |
| CC-728 | Auto memory switches | [memory](https://code.claude.com/docs/en/memory) |
| CC-729 | Added directories | [memory](https://code.claude.com/docs/en/memory) |
| CC-730 | Memory after compaction | [context-window](https://code.claude.com/docs/en/context-window) |
| CC-731 | Automatic saving | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-732 | Session picker | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-733 | What resume restores | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-734 | Names and titles | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-735 | `/branch` and `--fork-session` | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-736 | `/fork` | [commands](https://code.claude.com/docs/en/commands) |
| CC-737 | `/clear` | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-738 | `/compact [focus]` | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-739 | Auto-compaction | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-740 | Idle and early compaction | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-741 | What survives compaction | [context-window](https://code.claude.com/docs/en/context-window) |
| CC-742 | `/context [all]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-743 | Checkpoints | [checkpointing](https://code.claude.com/docs/en/checkpointing) |
| CC-744 | Rewind menu | [checkpointing](https://code.claude.com/docs/en/checkpointing) |
| CC-745 | Checkpoint limits | [checkpointing](https://code.claude.com/docs/en/checkpointing) |
| CC-746 | `/export [file]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-747 | `/copy [N]` | [commands](https://code.claude.com/docs/en/commands) |
| CC-748 | Retention | [claude-directory](https://code.claude.com/docs/en/claude-directory) |
| CC-749 | Storage location | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-750 | `/cd <path>` | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-751 | `/add-dir <path>` | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-752 | Archive sessions | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-753 | Scratchpad | [claude-directory](https://code.claude.com/docs/en/claude-directory) |
| CC-754 | Resume a running background session | [sessions](https://code.claude.com/docs/en/sessions) |
| CC-755 | Model aliases | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-756 | `/model` picker | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-757 | Model priority | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-758 | `opusplan` | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-759 | Effort levels | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-760 | Effort order | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-761 | `ultrathink` | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-762 | Ultracode | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-763 | Extended thinking | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-764 | Thinking display | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-765 | 1M context | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-766 | Fallback chain | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-767 | Fallback after a flagged request | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-768 | Fast mode | [fast-mode](https://code.claude.com/docs/en/fast-mode) |
| CC-769 | Retries | [errors](https://code.claude.com/docs/en/errors) |
| CC-770 | Stalled stream detection | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-771 | Custom model entry | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-772 | Unknown model windows | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-773 | Model allowlists | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-774 | `modelOverrides` | [model-config](https://code.claude.com/docs/en/model-config) |
| CC-775 | Bring your own endpoint | [llm-gateway-connect](https://code.claude.com/docs/en/llm-gateway-connect) |
| CC-776 | Gateway model discovery | [llm-gateway-connect](https://code.claude.com/docs/en/llm-gateway-connect) |
| CC-777 | Amazon Bedrock | [amazon-bedrock](https://code.claude.com/docs/en/amazon-bedrock) |
| CC-778 | Google Cloud Agent Platform | [google-vertex-ai](https://code.claude.com/docs/en/google-vertex-ai) |
| CC-779 | Microsoft Foundry | [microsoft-foundry](https://code.claude.com/docs/en/microsoft-foundry) |
| CC-780 | Claude Platform on AWS and Claude on Google Cloud (managed) | [claude-platform-on-aws](https://code.claude.com/docs/en/claude-platform-on-aws) |
| CC-781 | Prompt caching | [prompt-caching](https://code.claude.com/docs/en/prompt-caching) |
| CC-782 | Cache warnings | [prompt-caching](https://code.claude.com/docs/en/prompt-caching) |
| CC-783 | Retry display | [errors](https://code.claude.com/docs/en/errors) |
| CC-784 | What is not retried | [errors](https://code.claude.com/docs/en/errors) |
| CC-785 | Context overflow on send | [errors](https://code.claude.com/docs/en/errors) |
| CC-786 | Add a stdio server | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-787 | Add an HTTP server | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-788 | SSE and WebSocket servers | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-789 | Scopes | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-790 | `.mcp.json` format | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-791 | Variable expansion | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-792 | Project server approval | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-793 | Tool names | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-794 | `/mcp` panel | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-795 | OAuth 2.0 | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-796 | Preset OAuth settings | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-797 | `headersHelper` | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-798 | Tool search | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-799 | `alwaysLoad` | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-800 | Resources | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-801 | Prompts as commands | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-802 | Elicitation | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-803 | `list_changed` | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-804 | Reconnection | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-805 | Output limits | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-806 | Images in results | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-807 | Time limits | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-808 | Long calls move to the background | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-809 | MCP tasks | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-810 | MCP events and channels | [channels](https://code.claude.com/docs/en/channels) |
| CC-811 | `mcp serve` | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-812 | Import | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-813 | Tool annotations | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-814 | Schema repair | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-815 | Credential redaction in status | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-816 | claude.ai connectors | [mcp](https://code.claude.com/docs/en/mcp) |
| CC-817 | Discovery cache | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-818 | Built-in styles | [output-styles](https://code.claude.com/docs/en/output-styles) |
| CC-819 | Custom styles | [output-styles](https://code.claude.com/docs/en/output-styles) |
| CC-820 | `/usage` (`/cost`, `/stats`) | [costs](https://code.claude.com/docs/en/costs) |
| CC-821 | Plan usage bars and breakdown | [costs](https://code.claude.com/docs/en/costs) |
| CC-822 | Contract prices | [costs](https://code.claude.com/docs/en/costs) |
| CC-823 | Spinner line | [costs](https://code.claude.com/docs/en/costs) |
| CC-824 | Turn duration | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-825 | `/insights` | [costs](https://code.claude.com/docs/en/costs) |
| CC-826 | `/usage-credits`, `/upgrade`, `/passes`, `/rate-limit-options` | [commands](https://code.claude.com/docs/en/commands) |
| CC-827 | OS sandbox for shell commands | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-828 | `/sandbox` panel | [sandbox-setup](https://code.claude.com/docs/en/sandbox-setup) |
| CC-829 | Default write access | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-830 | Default read access | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-831 | Network allowlist | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-832 | Rules feed the sandbox | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-833 | Auto-allow mode | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-834 | Unsandboxed retry | [sandbox-setup](https://code.claude.com/docs/en/sandbox-setup) |
| CC-835 | Excluded commands | [sandbox-setup](https://code.claude.com/docs/en/sandbox-setup) |
| CC-836 | Fail closed | [sandbox-setup](https://code.claude.com/docs/en/sandbox-setup) |
| CC-837 | Credential masking | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-838 | Unsandboxed parts | [sandbox-reference](https://code.claude.com/docs/en/sandbox-reference) |
| CC-839 | Agent view | [agent-view](https://code.claude.com/docs/en/agent-view) |
| CC-840 | Send to background | [agent-view](https://code.claude.com/docs/en/agent-view) |
| CC-841 | Dispatch syntax | [agent-view](https://code.claude.com/docs/en/agent-view) |
| CC-842 | Filters in agent view | [agent-view](https://code.claude.com/docs/en/agent-view) |
| CC-843 | State as JSON | [agent-view](https://code.claude.com/docs/en/agent-view) |
| CC-844 | Supervisor process | [agent-view](https://code.claude.com/docs/en/agent-view) |
| CC-845 | Automatic isolation | [agent-view](https://code.claude.com/docs/en/agent-view) |
| CC-846 | Worktree sessions | [worktrees](https://code.claude.com/docs/en/worktrees) |
| CC-847 | Worktree clean-up | [worktrees](https://code.claude.com/docs/en/worktrees) |
| CC-848 | `.worktreeinclude` | [worktrees](https://code.claude.com/docs/en/worktrees) |
| CC-849 | Isolation enforcement | [worktrees](https://code.claude.com/docs/en/worktrees) |
| CC-850 | `/tasks` | [commands](https://code.claude.com/docs/en/commands) |
| CC-851 | Dynamic workflows | [workflows](https://code.claude.com/docs/en/workflows) |
| CC-852 | `/workflows` view | [workflows](https://code.claude.com/docs/en/workflows) |
| CC-853 | Saved workflows | [workflows](https://code.claude.com/docs/en/workflows) |
| CC-854 | Workflow approval | [workflows](https://code.claude.com/docs/en/workflows) |
| CC-855 | Structured agent output | [workflows](https://code.claude.com/docs/en/workflows) |
| CC-856 | `/deep-research` | [workflows](https://code.claude.com/docs/en/workflows) |
| CC-857 | `/loop [interval] [prompt]` | [scheduled-tasks](https://code.claude.com/docs/en/scheduled-tasks) |
| CC-858 | Session schedules | [scheduled-tasks](https://code.claude.com/docs/en/scheduled-tasks) |
| CC-859 | `/goal <condition>` | [goal](https://code.claude.com/docs/en/goal) |
| CC-860 | Messages between sessions | [cross-session-messaging](https://code.claude.com/docs/en/cross-session-messaging) |
| CC-861 | Messages to other machines or cloud sessions | [cross-session-messaging](https://code.claude.com/docs/en/cross-session-messaging) |
| CC-862 | Idle notice | [cross-session-messaging](https://code.claude.com/docs/en/cross-session-messaging) |
| CC-863 | Cloud scheduled tasks | [routines](https://code.claude.com/docs/en/routines) |
| CC-864 | Custom status line | [statusline](https://code.claude.com/docs/en/statusline) |
| CC-865 | Status line data | [statusline](https://code.claude.com/docs/en/statusline) |
| CC-866 | Rich status output | [statusline](https://code.claude.com/docs/en/statusline) |
| CC-867 | `/statusline <text>` | [statusline](https://code.claude.com/docs/en/statusline) |
| CC-868 | Themes | [terminal-config](https://code.claude.com/docs/en/terminal-config) |
| CC-869 | Custom themes | [terminal-config](https://code.claude.com/docs/en/terminal-config) |
| CC-870 | Keybindings file | [keybindings](https://code.claude.com/docs/en/keybindings) |
| CC-871 | Contexts and actions | [keybindings](https://code.claude.com/docs/en/keybindings) |
| CC-872 | Chords | [keybindings](https://code.claude.com/docs/en/keybindings) |
| CC-873 | Verbose and focus views | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-874 | Terminal title and progress | [terminal-config](https://code.claude.com/docs/en/terminal-config) |
| CC-875 | Screen reader mode | [accessibility](https://code.claude.com/docs/en/accessibility) |
| CC-876 | Reduced motion | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-877 | Markdown and code rendering | [interactive-mode](https://code.claude.com/docs/en/interactive-mode) |
| CC-878 | Prose width, time format, language | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-879 | Install and manage plugins | [plugins/install](https://code.claude.com/docs/en/plugins/install) |
| CC-880 | Marketplaces | [plugins/install](https://code.claude.com/docs/en/plugins/install) |
| CC-881 | Plugin parts | [plugins/components](https://code.claude.com/docs/en/plugins/components) |
| CC-882 | `plugin.json` | [plugins/manifest-reference](https://code.claude.com/docs/en/plugins/manifest-reference) |
| CC-883 | `marketplace.json` | [plugins/marketplace-reference](https://code.claude.com/docs/en/plugins/marketplace-reference) |
| CC-884 | User options | [plugins/manifest-reference](https://code.claude.com/docs/en/plugins/manifest-reference) |
| CC-885 | Path variables | [plugins/manifest-reference](https://code.claude.com/docs/en/plugins/manifest-reference) |
| CC-886 | Dependencies | [plugins/dependencies](https://code.claude.com/docs/en/plugins/dependencies) |
| CC-887 | Updates | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-888 | `plugin details` | [plugins/cli-reference](https://code.claude.com/docs/en/plugins/cli-reference) |
| CC-889 | `plugin init`, `validate`, `tag`, `configure` | [plugins/cli-reference](https://code.claude.com/docs/en/plugins/cli-reference) |
| CC-890 | `plugin eval` | [plugin-evals](https://code.claude.com/docs/en/plugin-evals) |
| CC-891 | Code intelligence plugins | [plugins/code-intelligence](https://code.claude.com/docs/en/plugins/code-intelligence) |
| CC-892 | Plugin monitors | [plugins/components](https://code.claude.com/docs/en/plugins/components) |
| CC-893 | Team plugins | [plugins/org](https://code.claude.com/docs/en/plugins/org) |
| CC-894 | Admin controls | [plugins/org](https://code.claude.com/docs/en/plugins/org) |
| CC-895 | Seeded plugins | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-896 | Mods | [plugins/mods/overview](https://code.claude.com/docs/en/plugins/mods/overview) |
| CC-897 | Mod tests and reload | [plugins/mods/test](https://code.claude.com/docs/en/plugins/mods/test) |
| CC-898 | Mod admin controls | [plugins/mods/admin](https://code.claude.com/docs/en/plugins/mods/admin) |
| CC-899 | Install hints from CLIs | [plugins/cli-hints](https://code.claude.com/docs/en/plugins/cli-hints) |
| CC-900 | Official and community marketplaces | [plugins/anthropic-marketplaces](https://code.claude.com/docs/en/plugins/anthropic-marketplaces) |
| CC-901 | `/plugin` panel | [plugins/cli-reference](https://code.claude.com/docs/en/plugins/cli-reference) |
| CC-902 | Marketplace source forms | [plugins/cli-reference](https://code.claude.com/docs/en/plugins/cli-reference) |
| CC-903 | Plugin JSON results | [plugins/cli-reference](https://code.claude.com/docs/en/plugins/cli-reference) |
| CC-904 | `plugin list --json` | [plugins/cli-reference](https://code.claude.com/docs/en/plugins/cli-reference) |
| CC-905 | Plugin files on disk | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-906 | Plugin version rule | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-907 | Plugin name conflicts | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-908 | Skills-folder plugins | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-909 | Plugin npm packages | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-910 | Path escape check | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-911 | Auto-update timing | [plugins/loading](https://code.claude.com/docs/en/plugins/loading) |
| CC-912 | Dependency tags | [plugins/dependencies](https://code.claude.com/docs/en/plugins/dependencies) |
| CC-913 | `plugin validate` exit codes | [plugins/cli-reference](https://code.claude.com/docs/en/plugins/cli-reference) |
| CC-914 | Language server offer | [plugins/code-intelligence](https://code.claude.com/docs/en/plugins/code-intelligence) |
| CC-915 | Plugin suggestions by relevance | [plugins/relevance](https://code.claude.com/docs/en/plugins/relevance) |
| CC-916 | Metrics and events export | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-917 | Metrics | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-918 | Core events | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-919 | Audit events | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-920 | Raw request and response bodies | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-921 | Traces (beta) | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-922 | Content off by default | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-923 | Attributes | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-924 | Dynamic headers and mTLS | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-925 | Vendor telemetry opt-out | [data-usage](https://code.claude.com/docs/en/data-usage) |
| CC-926 | Export intervals and temporality | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-927 | Safety event categories | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-928 | Repository attributes | [monitoring-usage](https://code.claude.com/docs/en/monitoring-usage) |
| CC-929 | WebFetch domain check | [data-usage](https://code.claude.com/docs/en/data-usage) |
| CC-930 | Managed settings file | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-931 | Drop-in folder | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-932 | MDM policy | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-933 | Server-managed settings | [server-managed-settings](https://code.claude.com/docs/en/server-managed-settings) |
| CC-934 | Source ranking and merge | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-935 | Policy helper | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-936 | Fail-closed parsing | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-937 | Policy visibility | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-938 | Permission lock | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-939 | Mode locks | [permissions](https://code.claude.com/docs/en/permissions) |
| CC-940 | Hook lock | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-941 | MCP control | [managed-mcp](https://code.claude.com/docs/en/managed-mcp) |
| CC-942 | Plugin-only customisation | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-943 | Version limits | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-944 | Login restrictions | [authentication](https://code.claude.com/docs/en/authentication) |
| CC-945 | Company announcements | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-946 | Embedding host policy | [managed-settings](https://code.claude.com/docs/en/managed-settings) |
| CC-947 | Self-hosted gateway | [claude-apps-gateway](https://code.claude.com/docs/en/claude-apps-gateway) |
| CC-948 | Native installer | [setup](https://code.claude.com/docs/en/setup) |
| CC-949 | Package managers | [setup](https://code.claude.com/docs/en/setup) |
| CC-950 | Platforms | [setup](https://code.claude.com/docs/en/setup) |
| CC-951 | Auto-update | [setup](https://code.claude.com/docs/en/setup) |
| CC-952 | Version floor | [setup](https://code.claude.com/docs/en/setup) |
| CC-953 | Release integrity | [setup](https://code.claude.com/docs/en/setup) |
| CC-954 | First run | [authentication](https://code.claude.com/docs/en/authentication) |
| CC-955 | Sign-in methods | [authentication](https://code.claude.com/docs/en/authentication) |
| CC-956 | Credential storage | [authentication](https://code.claude.com/docs/en/authentication) |
| CC-957 | Credential order | [authentication](https://code.claude.com/docs/en/authentication) |
| CC-958 | `apiKeyHelper` | [authentication](https://code.claude.com/docs/en/authentication) |
| CC-959 | Proxy and TLS | [network-config](https://code.claude.com/docs/en/network-config) |
| CC-960 | Error messages | [errors](https://code.claude.com/docs/en/errors) |
| CC-961 | Debug log | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-962 | Uninstall | [setup](https://code.claude.com/docs/en/setup) |
| CC-963 | Dev containers | [devcontainer](https://code.claude.com/docs/en/devcontainer) |
| CC-964 | Certificate stores | [network-config](https://code.claude.com/docs/en/network-config) |
| CC-965 | Client certificate rotation | [network-config](https://code.claude.com/docs/en/network-config) |
| CC-966 | Network rows in `/status` | [network-config](https://code.claude.com/docs/en/network-config) |
| CC-967 | Editor bridge | [vs-code-guide](https://code.claude.com/docs/en/vs-code-guide) |
| CC-968 | VS Code extension | [vs-code](https://code.claude.com/docs/en/vs-code) |
| CC-969 | JetBrains plugin | [jetbrains](https://code.claude.com/docs/en/jetbrains) |
| CC-970 | Editor links | [vs-code-guide](https://code.claude.com/docs/en/vs-code-guide) |
| CC-971 | Terminal deep links | [deep-links](https://code.claude.com/docs/en/deep-links) |
| CC-972 | Git commits and pull requests | [settings-reference](https://code.claude.com/docs/en/settings-reference) |
| CC-973 | GitHub Action | [github-actions](https://code.claude.com/docs/en/github-actions) |
| CC-974 | GitLab CI/CD | [gitlab-ci-cd](https://code.claude.com/docs/en/gitlab-ci-cd) |
| CC-975 | Cloud sessions on the web | [claude-code-on-the-web](https://code.claude.com/docs/en/claude-code-on-the-web) |
| CC-976 | Remote Control | [remote-control](https://code.claude.com/docs/en/remote-control) |
| CC-977 | Desktop app | [desktop](https://code.claude.com/docs/en/desktop) |
| CC-978 | Chrome integration | [chrome](https://code.claude.com/docs/en/chrome) |
| CC-979 | Computer use | [computer-use](https://code.claude.com/docs/en/computer-use) |
| CC-980 | Code Review, Approvals, PR Steward, security scans | [claude-ship](https://code.claude.com/docs/en/claude-ship) |
| CC-981 | Agent SDK | [agent-sdk/overview](https://code.claude.com/docs/en/agent-sdk/overview) |
| CC-982 | Variables in settings | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-983 | Boolean parsing | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-984 | `VERTEX_REGION_CLAUDE_<MODEL>` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-985 | `ANTHROPIC_DEFAULT_<FAMILY>_MODEL_NAME`, `_DESCRIPTION`, `_SUPPORTED_CAPABILITIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-986 | `ANTHROPIC_API_KEY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-987 | `ANTHROPIC_AUTH_TOKEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-988 | `ANTHROPIC_AWS_API_KEY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-989 | `ANTHROPIC_AWS_BASE_URL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-990 | `ANTHROPIC_AWS_WORKSPACE_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-991 | `ANTHROPIC_BASE_URL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-992 | `ANTHROPIC_BEDROCK_BASE_URL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-993 | `ANTHROPIC_BEDROCK_MANTLE_BASE_URL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-994 | `ANTHROPIC_BEDROCK_REGION_PREFIX` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-995 | `ANTHROPIC_BEDROCK_SERVICE_TIER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-996 | `ANTHROPIC_BETAS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-997 | `ANTHROPIC_CONFIG_DIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-998 | `ANTHROPIC_CUSTOM_HEADERS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-999 | `ANTHROPIC_CUSTOM_MODEL_OPTION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1000 | `ANTHROPIC_CUSTOM_MODEL_OPTION_DESCRIPTION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1001 | `ANTHROPIC_CUSTOM_MODEL_OPTION_NAME` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1002 | `ANTHROPIC_CUSTOM_MODEL_OPTION_SUPPORTED_CAPABILITIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1003 | `ANTHROPIC_DEFAULT_FABLE_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1004 | `ANTHROPIC_DEFAULT_HAIKU_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1005 | `ANTHROPIC_DEFAULT_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1006 | `ANTHROPIC_DEFAULT_OPUS_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1007 | `ANTHROPIC_DEFAULT_SONNET_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1008 | `ANTHROPIC_FEDERATION_RULE_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1009 | `ANTHROPIC_FOUNDRY_API_KEY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1010 | `ANTHROPIC_FOUNDRY_AUTH_TOKEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1011 | `ANTHROPIC_FOUNDRY_BASE_URL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1012 | `ANTHROPIC_FOUNDRY_RESOURCE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1013 | `ANTHROPIC_GOOGLE_CLOUD_BASE_URL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1014 | `ANTHROPIC_GOOGLE_CLOUD_LOCATION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1015 | `ANTHROPIC_GOOGLE_CLOUD_PROJECT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1016 | `ANTHROPIC_GOOGLE_CLOUD_WORKSPACE_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1017 | `ANTHROPIC_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1018 | `ANTHROPIC_ORGANIZATION_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1019 | `ANTHROPIC_PROFILE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1020 | `ANTHROPIC_SMALL_FAST_MODEL_AWS_REGION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1021 | `ANTHROPIC_VERTEX_BASE_URL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1022 | `ANTHROPIC_VERTEX_PROJECT_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1023 | `ANTHROPIC_WORKSPACE_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1024 | `API_FORCE_IDLE_TIMEOUT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1025 | `API_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1026 | `AWS_BEARER_TOKEN_BEDROCK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1027 | `BASH_DEFAULT_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1028 | `BASH_MAX_OUTPUT_LENGTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1029 | `BASH_MAX_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1030 | `BETA_TRACING_ENDPOINT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1031 | `CCR_FORCE_BUNDLE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1032 | `CLAUDECODE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1033 | `CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1034 | `CLAUDE_AGENT_SDK_MCP_NO_PREFIX` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1035 | `CLAUDE_ASYNC_AGENT_STALL_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1036 | `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1037 | `CLAUDE_AUTO_BACKGROUND_TASKS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1038 | `CLAUDE_AX_ANNOUNCEMENT_HOLD_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1039 | `CLAUDE_AX_PREPARK_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1040 | `CLAUDE_AX_SCREEN_READER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1041 | `CLAUDE_AX_STARTUP_QUIET_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1042 | `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1043 | `CLAUDE_BYTE_STREAM_IDLE_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1044 | `CLAUDE_CLIENT_PRESENCE_FILE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1045 | `CLAUDE_CODE_ACCESSIBILITY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1046 | `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1047 | `CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1048 | `CLAUDE_CODE_ALWAYS_ENABLE_EFFORT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1049 | `CLAUDE_CODE_API_KEY_HELPER_TTL_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1050 | `CLAUDE_CODE_ARTIFACT_AUTO_OPEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1051 | `CLAUDE_CODE_ARTIFACT_COMMENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1052 | `CLAUDE_CODE_ARTIFACT_COMMENTS_AUTOREACT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1053 | `CLAUDE_CODE_ARTIFACT_PUBLISH_EDITS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1054 | `CLAUDE_CODE_ATTRIBUTION_HEADER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1055 | `CLAUDE_CODE_ATTRIBUTION_PROJECT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1056 | `CLAUDE_CODE_AUTO_BACKGROUND_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1057 | `CLAUDE_CODE_AUTO_COMPACT_WINDOW` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1058 | `CLAUDE_CODE_AUTO_CONNECT_IDE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1059 | `CLAUDE_CODE_AUTO_MODE_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1060 | `CLAUDE_CODE_AUTO_MODE_SERVER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1061 | `CLAUDE_CODE_AUTOMOUNT_ROOTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1062 | `CLAUDE_CODE_AWS_CHAIN_RESOLVE_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1063 | `CLAUDE_CODE_BASH_EDIT_DIFF` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1064 | `CLAUDE_CODE_BG_TASKS_REPORT_RUNNING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1065 | `CLAUDE_CODE_BRIDGE_SESSION_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1066 | `CLAUDE_CODE_BS_AS_CTRL_BACKSPACE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1067 | `CLAUDE_CODE_CERT_STORE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1068 | `CLAUDE_CODE_CHILD_SESSION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1069 | `CLAUDE_CODE_CLIENT_CERT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1070 | `CLAUDE_CODE_CLIENT_KEY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1071 | `CLAUDE_CODE_CLIENT_KEY_PASSPHRASE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1072 | `CLAUDE_CODE_CONFIG_LOCK_WAIT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1073 | `CLAUDE_CODE_CUSTOM_HEADERS_HELPER_TTL_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1074 | `CLAUDE_CODE_DEBUG_LOGS_DIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1075 | `CLAUDE_CODE_DEBUG_LOG_LEVEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1076 | `CLAUDE_CODE_DIM_BEHIND_DIALOGS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1077 | `CLAUDE_CODE_DISABLE_1M_CONTEXT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1078 | `CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1079 | `CLAUDE_CODE_DISABLE_AGENT_PROGRESS_SUMMARIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1080 | `CLAUDE_CODE_DISABLE_AGENT_VIEW` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1081 | `CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1082 | `CLAUDE_CODE_DISABLE_ARTIFACT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1083 | `CLAUDE_CODE_DISABLE_ATTACHMENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1084 | `CLAUDE_CODE_DISABLE_AUTH_REFRESH_LOCK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1085 | `CLAUDE_CODE_DISABLE_AUTO_MEMORY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1086 | `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1087 | `CLAUDE_CODE_DISABLE_BEDROCK_CONTENT_TYPE_DEFAULT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1088 | `CLAUDE_CODE_DISABLE_BEDROCK_CONTENT_TYPE_GUARD` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1089 | `CLAUDE_CODE_DISABLE_BG_EXIT_HANDOFF` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1090 | `CLAUDE_CODE_DISABLE_BG_SHELL_PRESSURE_REAP` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1091 | `CLAUDE_CODE_DISABLE_BG_STABLE_PATH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1092 | `CLAUDE_CODE_DISABLE_BUNDLED_SKILLS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1093 | `CLAUDE_CODE_DISABLE_CFC_PROMPT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1094 | `CLAUDE_CODE_DISABLE_CLAUDE_MDS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1095 | `CLAUDE_CODE_DISABLE_CRON` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1096 | `CLAUDE_CODE_DISABLE_DANGEROUS_RM_TIMEOUT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1097 | `CLAUDE_CODE_DISABLE_DEFERRED_TOOL_RESUME` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1098 | `CLAUDE_CODE_DISABLE_EARLY_KEY_GUARD` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1099 | `CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1100 | `CLAUDE_CODE_DISABLE_EXPLORE_PLAN_AGENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1101 | `CLAUDE_CODE_DISABLE_FAST_MODE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1102 | `CLAUDE_CODE_DISABLE_FEATURE_FLAGS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1103 | `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1104 | `CLAUDE_CODE_DISABLE_FILE_CHECKPOINTING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1105 | `CLAUDE_CODE_DISABLE_FILE_MENTIONS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1106 | `CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1107 | `CLAUDE_CODE_DISABLE_INLINE_SHELL_RM_PROMPT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1108 | `CLAUDE_CODE_DISABLE_IN_PROCESS_SHELL_READS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1109 | `CLAUDE_CODE_DISABLE_LEGACY_MODEL_REMAP` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1110 | `CLAUDE_CODE_DISABLE_LOOPED_CROSS_CERT_DROP` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1111 | `CLAUDE_CODE_DISABLE_MCP_TASK_BACKGROUND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1112 | `CLAUDE_CODE_DISABLE_MODEL_ACCESS_FALLBACK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1113 | `CLAUDE_CODE_DISABLE_MOUNTED_DRIVE_RM_PROMPT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1114 | `CLAUDE_CODE_DISABLE_MOUSE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1115 | `CLAUDE_CODE_DISABLE_MOUSE_CLICKS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1116 | `CLAUDE_CODE_DISABLE_MTLS_RELOAD_ON_STALE_CONNECTION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1117 | `CLAUDE_CODE_DISABLE_NESTED_SESSION_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1118 | `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1119 | `CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1120 | `CLAUDE_CODE_DISABLE_NOTIFICATION_PRESENCE_CHECK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1121 | `CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1122 | `CLAUDE_CODE_DISABLE_PERMISSION_PROMPT_NOTIFY_HOOKS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1123 | `CLAUDE_CODE_DISABLE_POLICY_SKILLS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1124 | `CLAUDE_CODE_DISABLE_POWERSHELL_CMD_RM_DENY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1125 | `CLAUDE_CODE_DISABLE_PROXY_SCHEME_REPAIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1126 | `CLAUDE_CODE_DISABLE_REFUSAL_FALLBACK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1127 | `CLAUDE_CODE_DISABLE_REPLAYED_THINKING_PROBE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1128 | `CLAUDE_CODE_DISABLE_RESPONSE_COMPRESSION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1129 | `CLAUDE_CODE_DISABLE_SHELL_HEAD_START` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1130 | `CLAUDE_CODE_DISABLE_SHIP` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1131 | `CLAUDE_CODE_DISABLE_STREAM_DAMAGE_CHECK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1132 | `CLAUDE_CODE_DISABLE_STRUCTURED_OUTPUTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1133 | `CLAUDE_CODE_DISABLE_SUBSTITUTION_RM_PROMPT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1134 | `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1135 | `CLAUDE_CODE_DISABLE_THINKING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1136 | `CLAUDE_CODE_DISABLE_ULTRAREVIEW_TRUST_CHECK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1137 | `CLAUDE_CODE_DISABLE_ULTRATHINK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1138 | `CLAUDE_CODE_DISABLE_UNCHECKED_ACTIONS_ERROR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1139 | `CLAUDE_CODE_DISABLE_UNKNOWN_MODEL_WINDOW_ENFORCEMENT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1140 | `CLAUDE_CODE_DISABLE_VIRTUAL_SCROLL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1141 | `CLAUDE_CODE_DISABLE_WEB_FETCH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1142 | `CLAUDE_CODE_DISABLE_WINDOWS_SHELL_LAUNCHER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1143 | `CLAUDE_CODE_DISABLE_WORKFLOWS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1144 | `CLAUDE_CODE_DROP_UNAVAILABLE_DEFERRED_TOOL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1145 | `CLAUDE_CODE_EFFORT_LEVEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1146 | `CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1147 | `CLAUDE_CODE_EMIT_STARTUP_TIMING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1148 | `CLAUDE_CODE_ENABLE_AWAY_SUMMARY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1149 | `CLAUDE_CODE_ENABLE_BACKGROUND_PLUGIN_REFRESH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1150 | `CLAUDE_CODE_ENABLE_CFC` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1151 | `CLAUDE_CODE_ENABLE_FEEDBACK_SURVEY_FOR_OTEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1152 | `CLAUDE_CODE_ENABLE_FINE_GRAINED_TOOL_STREAMING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1153 | `CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1154 | `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1155 | `CLAUDE_CODE_ENABLE_SHARE_BUNDLE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1156 | `CLAUDE_CODE_ENABLE_TASKS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1157 | `CLAUDE_CODE_ENABLE_TELEMETRY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1158 | `CLAUDE_CODE_ENABLE_TODO_TOOLS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1159 | `CLAUDE_CODE_EVEN_MORE_DANGEROUSLY_SKIP_PERMISSIONS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1160 | `CLAUDE_CODE_EXIT_AFTER_STOP_DELAY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1161 | `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1162 | `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1163 | `CLAUDE_CODE_EXPERIMENTAL_MCP_EVENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1164 | `CLAUDE_CODE_EXTRA_BODY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1165 | `CLAUDE_CODE_FILE_READ_MAX_OUTPUT_TOKENS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1166 | `CLAUDE_CODE_FORCE_SESSION_PERSISTENCE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1167 | `CLAUDE_CODE_FORCE_STRIKETHROUGH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1168 | `CLAUDE_CODE_FORCE_SYNC_OUTPUT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1169 | `CLAUDE_CODE_FORCE_TERMINAL_IMAGES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1170 | `CLAUDE_CODE_FORK_SUBAGENT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1171 | `CLAUDE_CODE_FORWARD_SUBAGENT_TEXT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1172 | `CLAUDE_CODE_FULL_SIGN_IN_LINK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1173 | `CLAUDE_CODE_GATEWAY_HINT_HEADERS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1174 | `CLAUDE_CODE_GATEWAY_MODEL_DISCOVERY_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1175 | `CLAUDE_CODE_GIT_BASH_PATH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1176 | `CLAUDE_CODE_GLOB_HIDDEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1177 | `CLAUDE_CODE_GLOB_NO_IGNORE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1178 | `CLAUDE_CODE_GLOB_TIMEOUT_SECONDS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1179 | `CLAUDE_CODE_GOAL_CHECKIN_MINUTES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1180 | `CLAUDE_CODE_GOOGLE_CREDENTIAL_HOSTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1181 | `CLAUDE_CODE_GZIP_REQUEST_BODIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1182 | `CLAUDE_CODE_HIDE_CWD` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1183 | `CLAUDE_CODE_IDE_HOST_OVERRIDE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1184 | `CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1185 | `CLAUDE_CODE_IDE_SKIP_VALID_CHECK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1186 | `CLAUDE_CODE_IDLE_COMPACT_MIN_TOKENS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1187 | `CLAUDE_CODE_IMAGE_THUMBNAILS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1188 | `CLAUDE_CODE_LOOP_KEEPALIVE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1189 | `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1190 | `CLAUDE_CODE_MAX_CONTEXT_TOKENS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1191 | `CLAUDE_CODE_MAX_MCP_DESCRIPTION_LENGTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1192 | `CLAUDE_CODE_MAX_OUTPUT_TOKENS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1193 | `CLAUDE_CODE_MAX_RETRIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1194 | `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1195 | `CLAUDE_CODE_MAX_TOOL_USE_CONCURRENCY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1196 | `CLAUDE_CODE_MAX_TURNS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1197 | `CLAUDE_CODE_MAX_WEB_SEARCHES_PER_SESSION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1198 | `CLAUDE_CODE_MCP_ALLOWLIST_ENV` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1199 | `CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1200 | `CLAUDE_CODE_MCP_STARTUP_WAIT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1201 | `CLAUDE_CODE_MCP_TOOL_DISCOVERY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1202 | `CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1203 | `CLAUDE_CODE_MESSAGING_SOCKET` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1204 | `CLAUDE_CODE_MESSAGING_TOKEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1205 | `CLAUDE_CODE_NATIVE_CURSOR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1206 | `CLAUDE_CODE_NEW_INIT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1207 | `CLAUDE_CODE_NEW_PAINTER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1208 | `CLAUDE_CODE_NEW_RENDERER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1209 | `CLAUDE_CODE_NEW_VIRTUAL_LIST` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1210 | `CLAUDE_CODE_NONBLOCKING_STDOUT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1211 | `CLAUDE_CODE_NONSTREAMING_TIMEOUT_RETRIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1212 | `CLAUDE_CODE_NO_FLICKER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1213 | `CLAUDE_CODE_OAUTH_REFRESH_TOKEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1214 | `CLAUDE_CODE_OAUTH_SCOPES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1215 | `CLAUDE_CODE_OAUTH_TOKEN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1216 | `CLAUDE_CODE_OTEL_CONTENT_MAX_LENGTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1217 | `CLAUDE_CODE_OTEL_DIAG_STDERR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1218 | `CLAUDE_CODE_OTEL_FLUSH_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1219 | `CLAUDE_CODE_OTEL_HEADERS_HELPER_DEBOUNCE_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1220 | `CLAUDE_CODE_OTEL_SHUTDOWN_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1221 | `CLAUDE_CODE_OVERLOADED_RETRY_BASE_DELAY_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1222 | `CLAUDE_CODE_OVERLOADED_RETRY_MAX_DELAY_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1223 | `CLAUDE_CODE_PACKAGE_MANAGER_AUTO_UPDATE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1224 | `CLAUDE_CODE_PERFORCE_MODE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1225 | `CLAUDE_CODE_PLUGIN_CACHE_DIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1226 | `CLAUDE_CODE_PLUGIN_DIRS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1227 | `CLAUDE_CODE_PLUGIN_DIR_WATCH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1228 | `CLAUDE_CODE_PLUGIN_GIT_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1229 | `CLAUDE_CODE_PLUGIN_KEEP_MARKETPLACE_ON_FAILURE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1230 | `CLAUDE_CODE_PLUGIN_PREFER_HTTPS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1231 | `CLAUDE_CODE_PLUGIN_SEED_DIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1232 | `CLAUDE_CODE_POWERSHELL_RESPECT_EXECUTION_POLICY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1233 | `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1234 | `CLAUDE_CODE_PROCESS_WRAPPER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1235 | `CLAUDE_CODE_PROJECT_DIR_NAME` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1236 | `CLAUDE_CODE_PROMPT_CACHE_TTL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1237 | `CLAUDE_CODE_PROPAGATE_TRACEPARENT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1238 | `CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1239 | `CLAUDE_CODE_PROXY_RESOLVES_HOSTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1240 | `CLAUDE_CODE_REMOTE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1241 | `CLAUDE_CODE_REMOTE_SESSION_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1242 | `CLAUDE_CODE_RESTORE_CONFIG_FROM_BACKUP` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1243 | `CLAUDE_CODE_RESTRICTED` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1244 | `CLAUDE_CODE_RESUME_HINT_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1245 | `CLAUDE_CODE_RESUME_INTERRUPTED_TURN` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1246 | `CLAUDE_CODE_RESUME_INTERRUPTED_TURN_MAX_AGE_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1247 | `CLAUDE_CODE_RESUME_PROMPT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1248 | `CLAUDE_CODE_RESUME_SHOWS_CUT_OFF_CALLS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1249 | `CLAUDE_CODE_RETRY_WATCHDOG` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1250 | `CLAUDE_CODE_RETRY_WATCHDOG_MAX_WAIT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1251 | `CLAUDE_CODE_RETRY_WATCHDOG_USAGE_LIMIT_RECHECK_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1252 | `CLAUDE_CODE_SAFE_MODE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1253 | `CLAUDE_CODE_SCRIPT_CAPS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1254 | `CLAUDE_CODE_SCROLL_SPEED` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1255 | `CLAUDE_CODE_SESSIONEND_HOOKS_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1256 | `CLAUDE_CODE_SESSION_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1257 | `CLAUDE_CODE_SHELL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1258 | `CLAUDE_CODE_SHELL_PREFIX` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1259 | `CLAUDE_CODE_SHOW_HIDDEN_CHARACTERS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1260 | `CLAUDE_CODE_SIMPLE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1261 | `CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1262 | `CLAUDE_CODE_SKIP_ANTHROPIC_AWS_AUTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1263 | `CLAUDE_CODE_SKIP_ANTHROPIC_GOOGLE_CLOUD_AUTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1264 | `CLAUDE_CODE_SKIP_AWS_CRED_CACHE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1265 | `CLAUDE_CODE_SKIP_BEDROCK_AUTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1266 | `CLAUDE_CODE_SKIP_FAST_MODE_NETWORK_ERRORS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1267 | `CLAUDE_CODE_SKIP_FAST_MODE_ORG_CHECK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1268 | `CLAUDE_CODE_SKIP_FOUNDRY_AUTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1269 | `CLAUDE_CODE_SKIP_MANTLE_AUTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1270 | `CLAUDE_CODE_SKIP_MODEL_ACCESS_MEMORY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1271 | `CLAUDE_CODE_SKIP_PROMPT_HISTORY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1272 | `CLAUDE_CODE_SKIP_VERTEX_AUTH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1273 | `CLAUDE_CODE_STARTUP_FAILURE_RESULTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1274 | `CLAUDE_CODE_STOP_HOOK_BLOCK_CAP` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1275 | `CLAUDE_CODE_STRICT_INLINE_SHELL_RM_PROMPT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1276 | `CLAUDE_CODE_SUBAGENT_EFFORT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1277 | `CLAUDE_CODE_SUBAGENT_HISTORY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1278 | `CLAUDE_CODE_SUBAGENT_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1279 | `CLAUDE_CODE_SUBAGENT_MODEL_FORCE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1280 | `CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1281 | `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1282 | `CLAUDE_CODE_SYNC_PLUGIN_INSTALL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1283 | `CLAUDE_CODE_SYNC_PLUGIN_INSTALL_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1284 | `CLAUDE_CODE_SYNC_SKILLS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1285 | `CLAUDE_CODE_SYNC_SKILLS_INSTALL_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1286 | `CLAUDE_CODE_SYNC_SKILLS_WAIT_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1287 | `CLAUDE_CODE_SYNTAX_HIGHLIGHT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1288 | `CLAUDE_CODE_TASK_LIST_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1289 | `CLAUDE_CODE_TMPDIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1290 | `CLAUDE_CODE_TMUX_TRUECOLOR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1291 | `CLAUDE_CODE_TOOL_MEMORY_CGROUP_EXCLUDE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1292 | `CLAUDE_CODE_TOOL_MEMORY_LIMIT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1293 | `CLAUDE_CODE_TRANSCRIPT_LOCAL_GC` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1294 | `CLAUDE_CODE_USER_DIALOG_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1295 | `CLAUDE_CODE_USE_ANTHROPIC_AWS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1296 | `CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1297 | `CLAUDE_CODE_USE_BEDROCK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1298 | `CLAUDE_CODE_USE_FOUNDRY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1299 | `CLAUDE_CODE_USE_MANTLE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1300 | `CLAUDE_CODE_USE_POWERSHELL_TOOL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1301 | `CLAUDE_CODE_USE_VERTEX` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1302 | `CLAUDE_CODE_WARN_DISK_FREE_GIB` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1303 | `CLAUDE_CODE_WARN_MEMORY_FREE_GIB` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1304 | `CLAUDE_CODE_WEBFETCH_CACHE_TTL_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1305 | `CLAUDE_CODE_WEBFETCH_DEADLINE_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1306 | `CLAUDE_CODE_WEBFETCH_SILENCE_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1307 | `CLAUDE_CODE_WEB_SEARCH_MODEL` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1308 | `CLAUDE_CODE_WEB_SEARCH_REFILLS_PER_HOUR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1309 | `CLAUDE_CODE_WORKER_CHECKIN_SCHEDULE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1310 | `CLAUDE_CODE_WORKFLOW_MAX_CONCURRENT_AGENTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1311 | `CLAUDE_CODE_WORKFLOW_PREFIX_STAGGER_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1312 | `CLAUDE_CODE_YOU_SHOULD_KNOW_DEBUG` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1313 | `CLAUDE_CONFIG_DIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1314 | `CLAUDE_EFFORT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1315 | `CLAUDE_ENABLE_BYTE_WATCHDOG` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1316 | `CLAUDE_ENABLE_BYTE_WATCHDOG_BEDROCK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1317 | `CLAUDE_ENABLE_STREAM_WATCHDOG` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1318 | `CLAUDE_ENV_FILE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1319 | `CLAUDE_GATEWAY_KEY_EXCHANGES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1320 | `CLAUDE_JOB_DIR` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1321 | `CLAUDE_PID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1322 | `CLAUDE_REMOTE_CONTROL_SESSION_NAME_PREFIX` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1323 | `CLAUDE_STREAM_FIRST_BYTE_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1324 | `CLAUDE_STREAM_IDLE_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1325 | `DEBUG` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1326 | `DISABLE_AUTOUPDATER` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1327 | `DISABLE_AUTO_COMPACT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1328 | `DISABLE_COMPACT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1329 | `DISABLE_COST_WARNINGS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1330 | `DISABLE_DOCTOR_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1331 | `DISABLE_ERROR_REPORTING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1332 | `DISABLE_EXTRA_USAGE_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1333 | `DISABLE_FEEDBACK_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1334 | `DISABLE_INSTALLATION_CHECKS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1335 | `DISABLE_INSTALL_GITHUB_APP_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1336 | `DISABLE_INTERLEAVED_THINKING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1337 | `DISABLE_LOGIN_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1338 | `DISABLE_LOGOUT_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1339 | `DISABLE_PROMPT_CACHING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1340 | `DISABLE_PROMPT_CACHING_FABLE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1341 | `DISABLE_PROMPT_CACHING_HAIKU` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1342 | `DISABLE_PROMPT_CACHING_OPUS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1343 | `DISABLE_PROMPT_CACHING_SONNET` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1344 | `DISABLE_TELEMETRY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1345 | `DISABLE_UPDATES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1346 | `DISABLE_UPGRADE_COMMAND` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1347 | `DO_NOT_TRACK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1348 | `ENABLE_BETA_TRACING_DETAILED` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1349 | `ENABLE_CLAUDEAI_MCP_SERVERS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1350 | `ENABLE_PROMPT_CACHING_1H` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1351 | `ENABLE_TOOL_SEARCH` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1352 | `FORCE_AUTOUPDATE_PLUGINS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1353 | `FORCE_HYPERLINK` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1354 | `FORCE_PROMPT_CACHING_5M` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1355 | `HTTP_PROXY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1356 | `HTTPS_PROXY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1357 | `IS_DEMO` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1358 | `MAX_MCP_OUTPUT_TOKENS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1359 | `MAX_STRUCTURED_OUTPUT_RETRIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1360 | `MAX_THINKING_TOKENS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1361 | `MCP_CLIENT_SECRET` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1362 | `MCP_CONNECTION_NONBLOCKING` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1363 | `MCP_CONNECT_TIMEOUT_MS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1364 | `MCP_DISCOVERY_CACHE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1365 | `MCP_DISCOVERY_CACHE_MAX_STALE_S` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1366 | `MCP_DISCOVERY_CACHE_STRIKES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1367 | `MCP_DISCOVERY_CACHE_TTL_S` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1368 | `MCP_OAUTH_CALLBACK_PORT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1369 | `MCP_PROTOCOL_NEGOTIATION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1370 | `MCP_REMOTE_SERVER_CONNECTION_BATCH_SIZE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1371 | `MCP_SDK_GENERATION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1372 | `MCP_SERVER_CONNECTION_BATCH_SIZE` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1373 | `MCP_TIMEOUT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1374 | `MCP_TOOL_TIMEOUT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1375 | `NO_PROXY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1376 | `OTEL_ATTRIBUTE_VALUE_LENGTH_LIMIT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1377 | `OTEL_LOG_ASSISTANT_RESPONSES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1378 | `OTEL_LOG_MANAGED_SETTINGS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1379 | `OTEL_LOG_RAW_API_BODIES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1380 | `OTEL_LOG_TOOL_CONTENT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1381 | `OTEL_LOG_TOOL_DETAILS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1382 | `OTEL_LOG_USER_PROMPTS` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1383 | `OTEL_METRICS_INCLUDE_ACCOUNT_UUID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1384 | `OTEL_METRICS_INCLUDE_ENTRYPOINT` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1385 | `OTEL_METRICS_INCLUDE_REPOSITORY` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1386 | `OTEL_METRICS_INCLUDE_RESOURCE_ATTRIBUTES` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1387 | `OTEL_METRICS_INCLUDE_SESSION_ID` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1388 | `OTEL_METRICS_INCLUDE_VERSION` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1389 | `OTEL_RESOURCE_INCLUDE_HOST` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1390 | `SLASH_COMMAND_TOOL_CHAR_BUDGET` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1391 | `USE_BUILTIN_RIPGREP` | [env-vars](https://code.claude.com/docs/en/env-vars) |
| CC-1392 | `pluginRedirects` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1393 | `sandbox.network.allowLocalPorts` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1394 | `OTEL_LOG_TOOL_NAMES` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1395 | `OTEL_LOG_SYSTEM_PROMPTS` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1396 | `permissions.webFetchAllowRulesSkipAsk` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1397 | `sandbox.allowManagedExcludedCommandsOnly` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1398 | `lockedEffortLevel` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1399 | `BASH_DEFAULT_BACKGROUND_TIMEOUT_MS` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1400 | `CLAUDE_CODE_WORKFLOW_SUBAGENT_MODEL` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1401 | `CLAUDE_CODE_HORIZONTAL_SCROLL` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1402 | `CLAUDE_CODE_DISABLE_MCP_TASKS` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1403 | `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1404 | `CLAUDE_CODE_RETRY_WATCHDOG_MAX_USAGE_LIMIT_WAIT_MS`, `…_MAX_SUBAGENT_MODEL_LIMIT_WAIT_MS` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1405 | `optionalDependencies` | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CC-1406 | Argument completion | [CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
| CX-001 | Interactive start | [tui/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/cli.rs) |
| CX-002 | Model flag | [utils/cli/src/shared_options.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/shared_options.rs) |
| CX-003 | Image flag | [utils/cli/src/shared_options.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/shared_options.rs) |
| CX-004 | Sandbox flag | [utils/cli/src/sandbox_mode_cli_arg.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/sandbox_mode_cli_arg.rs) |
| CX-005 | Approval flag | [utils/cli/src/approval_mode_cli_arg.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/approval_mode_cli_arg.rs) |
| CX-006 | Bypass flag | [tui/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/cli.rs) |
| CX-007 | Automatic approval flag | [utils/cli/src/shared_options.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/shared_options.rs) |
| CX-008 | Working directory | [utils/cli/src/shared_options.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/shared_options.rs) |
| CX-009 | Extra writable folders | [utils/cli/src/shared_options.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/shared_options.rs) |
| CX-010 | Config override | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-011 | Profile flag | [utils/cli/src/shared_options.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/shared_options.rs) |
| CX-012 | Feature toggles | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-013 | Live search flag | [tui/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/cli.rs) |
| CX-014 | Inline mode flag | [tui/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/cli.rs) |
| CX-015 | Strict config | [tui/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/cli.rs) |
| CX-016 | Worktree flag | [docs: environments/git-worktrees](https://learn.chatgpt.com/docs/environments/git-worktrees) |
| CX-017 | Local model flag | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-018 | Remote server flag | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-019 | Background server opt-out | [tui/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/cli.rs) |
| CX-020 | Cloud flags | [utils/cli/src/cloud_options.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/utils/cli/src/cloud_options.rs) |
| CX-021 | Hook trust bypass | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-022 | Resume | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-023 | Fork | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-024 | Archive, unarchive, delete | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-025 | Queue a message | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-026 | Session dashboard | [release 0.149.0](https://github.com/openai/codex/releases/tag/rust-v0.149.0) |
| CX-027 | Login | [docs: auth](https://learn.chatgpt.com/docs/auth) |
| CX-028 | Login status and logout | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-029 | MCP admin | [cli/src/mcp_cmd.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/mcp_cmd.rs) |
| CX-030 | Plugin admin | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-031 | Sandbox runner | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-032 | Policy checker | [docs: agent-configuration/rules](https://learn.chatgpt.com/docs/agent-configuration/rules) |
| CX-033 | Doctor | [cli/src/doctor.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/doctor.rs) |
| CX-034 | Feature admin | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-035 | Shell completion | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-036 | Self-update command | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-037 | Prompt debugging | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-038 | Desktop launcher | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-039 | Remote control | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-040 | Session migration | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-041 | One-shot run | [docs: non-interactive-mode](https://learn.chatgpt.com/docs/non-interactive-mode) |
| CX-042 | Stdin prompt | [exec/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/cli.rs) |
| CX-043 | JSONL stream | [exec/src/exec_events.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/exec_events.rs) |
| CX-044 | Thread and turn events | [exec/src/exec_events.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/exec_events.rs) |
| CX-045 | Item events | [exec/src/exec_events.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/exec_events.rs) |
| CX-046 | Item types | [exec/src/exec_events.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/exec_events.rs) |
| CX-047 | Usage fields | [exec/src/exec_events.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/exec_events.rs) |
| CX-048 | Structured output | [docs: non-interactive-mode](https://learn.chatgpt.com/docs/non-interactive-mode) |
| CX-049 | Last message file | [docs: non-interactive-mode](https://learn.chatgpt.com/docs/non-interactive-mode) |
| CX-050 | No saved session | [docs: non-interactive-mode](https://learn.chatgpt.com/docs/non-interactive-mode) |
| CX-051 | Headless resume and fork | [exec/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/cli.rs) |
| CX-052 | Headless safety defaults | [docs: non-interactive-mode](https://learn.chatgpt.com/docs/non-interactive-mode) |
| CX-053 | Project trust in automation | [docs: non-interactive-mode](https://learn.chatgpt.com/docs/non-interactive-mode) |
| CX-054 | Clean-room run | [exec/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/cli.rs) |
| CX-055 | Headless tuning flags | [exec/src/launch_flags.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/launch_flags.rs) |
| CX-056 | Attach to a server | [release 0.171.0](https://github.com/openai/codex/releases/tag/rust-v0.171.0) |
| CX-057 | CI credentials | [docs: config-file/environment-variables](https://learn.chatgpt.com/docs/config-file/environment-variables) |
| CX-058 | GitHub Action | [docs: github-action](https://learn.chatgpt.com/docs/github-action) |
| CX-059 | Send and steer | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-060 | Queue a follow-up | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-061 | Edit a queued message | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-062 | New line | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-063 | Interrupt | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-064 | Edit an earlier prompt | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-065 | File mention | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-066 | Mention other tasks | [release 0.150.0](https://github.com/openai/codex/releases/tag/rust-v0.150.0) |
| CX-067 | Skill mention | [docs: build-skills](https://learn.chatgpt.com/docs/build-skills) |
| CX-068 | Shell line | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-069 | Prompt history | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-070 | External editor | [docs: codex/cli](https://learn.chatgpt.com/docs/codex/cli) |
| CX-071 | Copy last reply | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-072 | Reasoning effort keys | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-073 | Transcript view and search | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-074 | Transcript selection | [release 0.166.0](https://github.com/openai/codex/releases/tag/rust-v0.166.0) |
| CX-075 | Side chat key | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-076 | Shortcut help and leader | [release 0.163.0](https://github.com/openai/codex/releases/tag/rust-v0.163.0) |
| CX-077 | Custom key bindings | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-078 | Emacs editing keys | [tui/src/keymap.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/keymap.rs) |
| CX-079 | Vim mode | [release 0.177.0](https://github.com/openai/codex/releases/tag/rust-v0.177.0) |
| CX-080 | Undo and redo in the composer | [release 0.171.0](https://github.com/openai/codex/releases/tag/rust-v0.171.0) |
| CX-081 | Paste handling | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-082 | Image paste and preview | [release 0.167.0](https://github.com/openai/codex/releases/tag/rust-v0.167.0) |
| CX-083 | Rich rendering | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-084 | Clickable links | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-085 | Raw output mode | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-086 | Docked workspace | [release 0.171.0](https://github.com/openai/codex/releases/tag/rust-v0.171.0) |
| CX-087 | Notifications | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-088 | Voice conversation | [release 0.156.0](https://github.com/openai/codex/releases/tag/rust-v0.156.0) |
| CX-089 | Screen reader support | [tui/src/screen_reader.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/screen_reader.rs) |
| CX-090 | Typing before startup finishes | [release 0.148.0](https://github.com/openai/codex/releases/tag/rust-v0.148.0) |
| CX-091 | /model and /fast | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-092 | /permissions | [tui/src/slash_command.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/slash_command.rs) |
| CX-093 | /plan | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-094 | /goal | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-095 | /persistent | [release 0.178.0](https://github.com/openai/codex/releases/tag/rust-v0.178.0) |
| CX-096 | /review | [docs: code-review](https://learn.chatgpt.com/docs/code-review) |
| CX-097 | /init | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-098 | /compact | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-099 | /recap | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-100 | /new, /clear, /resume, /fork, /rename | [tui/src/slash_command.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/slash_command.rs) |
| CX-101 | /archive and /delete | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-102 | /side and /btw | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-103 | /worktree | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-104 | /cd and /pwd | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-105 | /diff | [release 0.175.0](https://github.com/openai/codex/releases/tag/rust-v0.175.0) |
| CX-106 | /copy and /export | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-107 | /status | [release 0.174.0](https://github.com/openai/codex/releases/tag/rust-v0.174.0) |
| CX-108 | /usage | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-109 | /skills, /plugins, /apps, /hooks, /mcp | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-110 | /agents and /subagents | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-111 | /ps and /stop | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-112 | /config, /theme, /statusline, /title, /tui, /keymap, /vim, /raw | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-113 | /presets | [release 0.164.0](https://github.com/openai/codex/releases/tag/rust-v0.164.0) |
| CX-114 | /ide | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-115 | /import | [release 0.145.0](https://github.com/openai/codex/releases/tag/rust-v0.145.0) |
| CX-116 | /memories | [docs: customization/memories](https://learn.chatgpt.com/docs/customization/memories) |
| CX-117 | /experimental and /debug-config | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-118 | /approve | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-119 | /daemon, /rc, /warnings | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-120 | /feedback | [release 0.169.0](https://github.com/openai/codex/releases/tag/rust-v0.169.0) |
| CX-121 | /daybreak, /dot, /app, /pets, /logout, /exit | [tui/src/slash_command.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/slash_command.rs) |
| CX-122 | Tab completion of arguments | [release 0.172.0](https://github.com/openai/codex/releases/tag/rust-v0.172.0) |
| CX-123 | Custom prompts | [docs: custom-prompts](https://learn.chatgpt.com/docs/custom-prompts) |
| CX-124 | exec_command | [core/src/tools/handlers/shell_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/shell_spec.rs) |
| CX-125 | write_stdin | [core/src/tools/handlers/shell_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/shell_spec.rs) |
| CX-126 | Process limits | [core/src/unified_exec/mod.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/unified_exec/mod.rs) |
| CX-127 | apply_patch | [core/assets/tools/apply_patch.lark](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/assets/tools/apply_patch.lark) |
| CX-128 | update_plan | [core/src/tools/handlers/plan_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/plan_spec.rs) |
| CX-129 | view_image | [core/src/tools/handlers/view_image_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/view_image_spec.rs) |
| CX-130 | Web search | [docs: web-search](https://learn.chatgpt.com/docs/web-search) |
| CX-131 | request_user_input | [core/src/tools/handlers/request_user_input_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/request_user_input_spec.rs) |
| CX-132 | request_permissions | [core/src/tools/handlers/shell_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/shell_spec.rs) |
| CX-133 | Subagent tools | [core/src/tools/handlers/multi_agents_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/multi_agents_spec.rs) |
| CX-134 | Tool search | [core/src/tools/handlers/tool_search_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/tool_search_spec.rs) |
| CX-135 | MCP resource tools | [core/src/tools/handlers/mcp_resource_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/mcp_resource_spec.rs) |
| CX-136 | Goal tools | [tools/src/goal_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tools/src/goal_spec.rs) |
| CX-137 | Context tools | [core/src/tools/handlers/new_context_window.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/new_context_window.rs) |
| CX-138 | Sleep and clock | [core/src/tools/handlers/sleep.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/sleep.rs) |
| CX-139 | Image generation | [release 0.158.0](https://github.com/openai/codex/releases/tag/rust-v0.158.0) |
| CX-140 | Code Mode | [features/src/lib.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/features/src/lib.rs) |
| CX-141 | Parallel read-only tools | [release 0.163.0](https://github.com/openai/codex/releases/tag/rust-v0.163.0) |
| CX-142 | Shell snapshot | [core/src/shell_snapshot.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/shell_snapshot.rs) |
| CX-143 | Approval policies | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-144 | Default mode | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-145 | Folder trust | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-146 | Protected paths | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-147 | Network off by default | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-148 | macOS sandbox | [sandboxing/src/seatbelt.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/sandboxing/src/seatbelt.rs) |
| CX-149 | Linux sandbox | [linux-sandbox/README.md](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/linux-sandbox/README.md) |
| CX-150 | Legacy Landlock | [linux-sandbox/README.md](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/linux-sandbox/README.md) |
| CX-151 | Windows sandbox | [docs: windows/windows-sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox) |
| CX-152 | WSL | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-153 | Permission profiles | [docs: permissions](https://learn.chatgpt.com/docs/permissions) |
| CX-154 | Domain allowlist proxy | [docs: agent-approvals-security](https://learn.chatgpt.com/docs/agent-approvals-security) |
| CX-155 | Transparent TCP | [linux-sandbox/README.md](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/linux-sandbox/README.md) |
| CX-156 | Command rules | [docs: agent-configuration/rules](https://learn.chatgpt.com/docs/agent-configuration/rules) |
| CX-157 | Remember an approval | [docs: agent-configuration/rules](https://learn.chatgpt.com/docs/agent-configuration/rules) |
| CX-158 | Automatic reviewer | [docs: sandboxing/auto-review](https://learn.chatgpt.com/docs/sandboxing/auto-review) |
| CX-159 | Escalation request | [core/src/tools/handlers/shell_spec.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/tools/handlers/shell_spec.rs) |
| CX-160 | Input approval | [features/src/lib.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/features/src/lib.rs) |
| CX-161 | Shell environment policy | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-162 | Process hardening | [process-hardening/src/lib.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/process-hardening/src/lib.rs) |
| CX-163 | Touch ID for MCP requests | [release 0.155.0](https://github.com/openai/codex/releases/tag/rust-v0.155.0) |
| CX-164 | File layers | [docs: config-file/config-basic](https://learn.chatgpt.com/docs/config-file/config-basic) |
| CX-165 | Home folder | [docs: config-file/environment-variables](https://learn.chatgpt.com/docs/config-file/environment-variables) |
| CX-166 | Keys blocked in projects | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-167 | Schema | [core/config.schema.json](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/config.schema.json) |
| CX-168 | Model keys | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-169 | Compaction keys | [core/config.schema.json](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/config.schema.json) |
| CX-170 | Status line and title | [tui/src/bottom_pane/status_line_setup.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/bottom_pane/status_line_setup.rs) |
| CX-171 | Themes | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-172 | Animation switches | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-173 | Discovery order | [docs: agent-configuration/agents-md](https://learn.chatgpt.com/docs/agent-configuration/agents-md) |
| CX-174 | Size limit | [docs: agent-configuration/agents-md](https://learn.chatgpt.com/docs/agent-configuration/agents-md) |
| CX-175 | Fallback names and roots | [docs: agent-configuration/agents-md](https://learn.chatgpt.com/docs/agent-configuration/agents-md) |
| CX-176 | Skill format | [docs: build-skills](https://learn.chatgpt.com/docs/build-skills) |
| CX-177 | Progressive loading | [docs: build-skills](https://learn.chatgpt.com/docs/build-skills) |
| CX-178 | Disable and bundled skills | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-179 | Events | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-180 | Handlers | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-181 | Handler options | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-182 | Trust | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-183 | Claude Code compatibility | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-184 | Plugin package | [docs: build-plugins](https://learn.chatgpt.com/docs/build-plugins) |
| CX-185 | Marketplaces | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-186 | Apps and connectors | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-187 | Built-in agents | [docs: agent-configuration/subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) |
| CX-188 | Custom agents | [docs: agent-configuration/subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) |
| CX-189 | Limits and defaults | [docs: agent-configuration/subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) |
| CX-190 | Inherited permissions | [docs: agent-configuration/subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) |
| CX-191 | Local and HTTP servers | [docs: extend/mcp](https://learn.chatgpt.com/docs/extend/mcp) |
| CX-192 | OAuth | [docs: extend/mcp](https://learn.chatgpt.com/docs/extend/mcp) |
| CX-193 | Tool filters and approvals | [docs: extend/mcp](https://learn.chatgpt.com/docs/extend/mcp) |
| CX-194 | Startup behaviour | [docs: extend/mcp](https://learn.chatgpt.com/docs/extend/mcp) |
| CX-195 | Server instructions, elicitation, tasks | [release 0.180.0](https://github.com/openai/codex/releases/tag/rust-v0.180.0) |
| CX-196 | Codex as an MCP server | [docs: mcp-server](https://learn.chatgpt.com/docs/mcp-server) |
| CX-197 | Session file | [rollout/src/rollout_file_name.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/rollout/src/rollout_file_name.rs) |
| CX-198 | Session picker | [release 0.165.0](https://github.com/openai/codex/releases/tag/rust-v0.165.0) |
| CX-199 | Resume directory | [docs: developer-commands](https://learn.chatgpt.com/docs/developer-commands) |
| CX-200 | Automatic compaction | [protocol/src/openai_models.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/protocol/src/openai_models.rs) |
| CX-201 | File undo | [issue 9203](https://github.com/openai/codex/issues/9203) |
| CX-202 | Memories | [features/src/lib.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/features/src/lib.rs) |
| CX-203 | Prompt history file | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-204 | Command line review | [exec/src/cli.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/exec/src/cli.rs) |
| CX-205 | Review rules | [docs: agent-configuration/agents-md](https://learn.chatgpt.com/docs/agent-configuration/agents-md) |
| CX-206 | App server | [docs: app-server](https://learn.chatgpt.com/docs/app-server) |
| CX-207 | Generated schemas | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-208 | Background server | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-209 | SDKs | [docs: codex-sdk](https://learn.chatgpt.com/docs/codex-sdk) |
| CX-210 | IDE extension | [docs: codex/ide](https://learn.chatgpt.com/docs/codex/ide) |
| CX-211 | Agent Client Protocol | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-212 | Remote execution | [cli/src/main.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/cli/src/main.rs) |
| CX-213 | LSP | [issue 8745](https://github.com/openai/codex/issues/8745) |
| CX-214 | Formatters | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-215 | Built-in providers | [model-provider-info/src/lib.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/model-provider-info/src/lib.rs) |
| CX-216 | Custom providers | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-217 | Retry defaults | [model-provider-info/src/lib.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/model-provider-info/src/lib.rs) |
| CX-218 | WebSocket transport | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-219 | Model catalogue | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-220 | Reasoning levels | [docs: agent-configuration/subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) |
| CX-221 | Corporate proxy and certificates | [docs: config-file/environment-variables](https://learn.chatgpt.com/docs/config-file/environment-variables) |
| CX-222 | Context and token display | [tui/src/bottom_pane/status_line_setup.rs](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/tui/src/bottom_pane/status_line_setup.rs) |
| CX-223 | Limit warnings | [release 0.178.0](https://github.com/openai/codex/releases/tag/rust-v0.178.0) |
| CX-224 | Product analytics | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-225 | OpenTelemetry | [docs: config-file/config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced) |
| CX-226 | Managed requirements | [docs: enterprise/managed-configuration](https://learn.chatgpt.com/docs/enterprise/managed-configuration) |
| CX-227 | What can be enforced | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-228 | Managed hooks only | [docs: hooks](https://learn.chatgpt.com/docs/hooks) |
| CX-229 | Credential storage | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-230 | Workload identity | [docs: config-file/environment-variables](https://learn.chatgpt.com/docs/config-file/environment-variables) |
| CX-231 | Install methods | [docs: codex/cli](https://learn.chatgpt.com/docs/codex/cli) |
| CX-232 | Update check | [docs: config-file/config-reference](https://learn.chatgpt.com/docs/config-file/config-reference) |
| CX-233 | Download size | [release 0.180.0](https://github.com/openai/codex/releases/tag/rust-v0.180.0) |
| OC-001 | Interactive start | [docs: cli](https://opencode.ai/docs/cli/) |
| OC-002 | Continue and session flags | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-003 | Automatic approval | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-004 | Server choice | [docs: cli](https://opencode.ai/docs/cli/) |
| OC-005 | Logs to stderr | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-006 | Shell completion | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-007 | Mini interface | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-008 | Session admin | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-009 | Redacted export | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-010 | Credential admin | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-011 | Model list | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-012 | MCP admin | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-013 | Plugin admin | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-014 | Usage statistics | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-015 | API from the shell | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-016 | Service control | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-017 | Reload config | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-018 | Remote machines | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-019 | Diagnostics | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-020 | Uninstall | [docs: cli](https://opencode.ai/docs/cli/) |
| OC-021 | One-shot run | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-022 | Run options | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-023 | Archived runs | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-024 | JSON output | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-025 | Event types | [cli/src/run/noninteractive.ts](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli/src/run/noninteractive.ts) |
| OC-026 | Slash commands in run | [issue 49903](https://github.com/anomalyco/opencode/issues/49903) |
| OC-027 | Structured output | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-028 | CI example | [docs: cli/commands](https://opencode.ai/docs/cli/commands/) |
| OC-029 | Send, steer and queue | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-030 | Manage the queue | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-031 | New line | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-032 | File mention | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-033 | Shell mode | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-034 | Command palette | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-035 | External editor | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-036 | Model, agent and variant keys | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-037 | Session tabs | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-038 | Terminal pane | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-039 | Diff viewer | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-040 | Find and timeline | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-041 | Prompt stash | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-042 | Prompt history | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-043 | Which-key panel | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-044 | Custom key bindings | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-045 | Side question | [docs: cli/tui](https://opencode.ai/docs/cli/tui/) |
| OC-046 | Background a running tool | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-047 | Alerts | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-048 | Paste and image preview | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-049 | Math and diagrams | [cli-rs/docs/architecture.md](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/docs/architecture.md) |
| OC-050 | Settings screen | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-051 | Sessions | [tui/src](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/tui/src) |
| OC-052 | Undo and redo | [docs: snapshots](https://opencode.ai/docs/snapshots/) |
| OC-053 | Models and agents | [tui/src](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/tui/src) |
| OC-054 | Accounts | [tui/src](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/tui/src) |
| OC-055 | Workspace | [tui/src](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/tui/src) |
| OC-056 | Extensions | [tui/src](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/tui/src) |
| OC-057 | Service | [tui/src](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/tui/src) |
| OC-058 | Built-in prompt commands | [core/src/plugin/command/review.txt](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/plugin/command/review.txt) |
| OC-059 | Custom commands | [docs: commands](https://opencode.ai/docs/commands/) |
| OC-060 | Goal | [core/src/plugin/goal.ts](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/plugin/goal.ts) |
| OC-061 | read | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-062 | edit | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-063 | write | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-064 | patch | [core/src/tool/model-policy.ts](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/tool/model-policy.ts) |
| OC-065 | glob | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-066 | grep | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-067 | shell | [core/src/tool/plugin/shell.ts](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/tool/plugin/shell.ts) |
| OC-068 | webfetch | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-069 | websearch | [docs: websearch](https://opencode.ai/docs/websearch/) |
| OC-070 | question | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-071 | skill | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-072 | subagent | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-073 | execute (Code Mode) | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-074 | Session tools | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-075 | Worktree tools | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-076 | Todo list | [docs: config](https://opencode.ai/docs/config/) |
| OC-077 | Image and video generation | [docs: config](https://opencode.ai/docs/config/) |
| OC-078 | Browser tools | [docs: tools](https://opencode.ai/docs/tools/) |
| OC-079 | Output limits | [docs: config](https://opencode.ai/docs/config/) |
| OC-080 | Automations | [opencode.ai/config.json](https://opencode.ai/config.json) |
| OC-081 | Ordered rules | [docs: permissions](https://opencode.ai/docs/permissions/) |
| OC-082 | Defaults | [docs: permissions](https://opencode.ai/docs/permissions/) |
| OC-083 | Approval choices | [docs: permissions](https://opencode.ai/docs/permissions/) |
| OC-084 | Saved approvals | [issue 48456](https://github.com/anomalyco/opencode/issues/48456) |
| OC-085 | Shell scanner | [docs: permissions](https://opencode.ai/docs/permissions/) |
| OC-086 | OS sandbox | [docs: permissions](https://opencode.ai/docs/permissions/) |
| OC-087 | Automatic reviewer | [issue 37564](https://github.com/anomalyco/opencode/issues/37564) |
| OC-088 | Plan agent | [docs: agents](https://opencode.ai/docs/agents/) |
| OC-089 | Environment secrets | [core/src/env-secret](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/env-secret) |
| OC-090 | Locations and merge | [docs: config](https://opencode.ai/docs/config/) |
| OC-091 | Schema | [opencode.ai/config.json](https://opencode.ai/config.json) |
| OC-092 | Substitution | [docs: config](https://opencode.ai/docs/config/) |
| OC-093 | Inline config | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-094 | Separate TUI settings | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-095 | Watcher and idle unload | [docs: config](https://opencode.ai/docs/config/) |
| OC-096 | V1 migration | [docs: migrate-v1](https://opencode.ai/docs/migrate-v1/) |
| OC-097 | Themes | [docs: cli/theme](https://opencode.ai/docs/cli/theme/) |
| OC-098 | Discovery | [docs: instructions](https://opencode.ai/docs/instructions/) |
| OC-099 | Nested files on demand | [docs: instructions](https://opencode.ai/docs/instructions/) |
| OC-100 | Live updates | [docs: instructions](https://opencode.ai/docs/instructions/) |
| OC-101 | Extra sources | [docs: instructions](https://opencode.ai/docs/instructions/) |
| OC-102 | Locations | [docs: skills](https://opencode.ai/docs/skills/) |
| OC-103 | Invocation control | [docs: skills](https://opencode.ai/docs/skills/) |
| OC-104 | Plugin API | [docs: build/plugins/server](https://opencode.ai/docs/build/plugins/server/) |
| OC-105 | Runtime hooks | [docs: build/plugins/server](https://opencode.ai/docs/build/plugins/server/) |
| OC-106 | Shell-script hooks | [docs: build/plugins/server](https://opencode.ai/docs/build/plugins/server/) |
| OC-107 | TUI plugins | [docs: build/plugins/cli](https://opencode.ai/docs/build/plugins/cli/) |
| OC-108 | Loading and updates | [docs: plugins](https://opencode.ai/docs/plugins/) |
| OC-109 | Plugin safety | [docs: policies](https://opencode.ai/docs/policies/) |
| OC-110 | Built-in agents | [docs: agents](https://opencode.ai/docs/agents/) |
| OC-111 | Custom agents | [docs: agents](https://opencode.ai/docs/agents/) |
| OC-112 | Nesting | [docs: config](https://opencode.ai/docs/config/) |
| OC-113 | Navigation | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-114 | Servers | [docs: mcp-servers](https://opencode.ai/docs/mcp-servers/) |
| OC-115 | OAuth | [docs: mcp-servers](https://opencode.ai/docs/mcp-servers/) |
| OC-116 | Tools through Code Mode | [docs: mcp-servers](https://opencode.ai/docs/mcp-servers/) |
| OC-117 | Timeouts and pooling | [docs: mcp-servers](https://opencode.ai/docs/mcp-servers/) |
| OC-118 | Reconnect | [issue 52237](https://github.com/anomalyco/opencode/issues/52237) |
| OC-119 | OpenCode as an MCP server | [cli-rs/crates/cli/src/args.rs](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/cli-rs/crates/cli/src/args.rs) |
| OC-120 | Storage | [core/src/database/database.ts](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/database/database.ts) |
| OC-121 | File snapshots | [docs: snapshots](https://opencode.ai/docs/snapshots/) |
| OC-122 | Compaction | [docs: compaction](https://opencode.ai/docs/compaction/) |
| OC-123 | Background compaction | [docs: compaction](https://opencode.ai/docs/compaction/) |
| OC-124 | Provider compaction | [docs: compaction](https://opencode.ai/docs/compaction/) |
| OC-125 | Cache warming | [docs: warming](https://opencode.ai/docs/warming/) |
| OC-126 | Overflow recovery | [docs: compaction](https://opencode.ai/docs/compaction/) |
| OC-127 | Session sharing | [opencode.ai/config.json](https://opencode.ai/config.json) |
| OC-128 | References | [docs: references](https://opencode.ai/docs/references/) |
| OC-129 | Review command | [core/src/plugin/command/review.txt](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/plugin/command/review.txt) |
| OC-130 | HTTP API | [docs: build/api](https://opencode.ai/docs/build/api/) |
| OC-131 | Web UI and pairing | [docs: cli/web](https://opencode.ai/docs/cli/web/) |
| OC-132 | Clients and SDK | [docs: build/sdk](https://opencode.ai/docs/build/sdk/) |
| OC-133 | Agent Client Protocol | [docs: cli/acp](https://opencode.ai/docs/cli/acp/) |
| OC-134 | Editor context | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-135 | VS Code extension | [issue 11176](https://github.com/anomalyco/opencode/issues/11176) |
| OC-136 | Desktop app | [release v2.6.0](https://github.com/anomalyco/opencode/releases/tag/v2.6.0) |
| OC-137 | LSP | [issue 38528](https://github.com/anomalyco/opencode/issues/38528) |
| OC-138 | Formatters | [docs: formatters](https://opencode.ai/docs/formatters/) |
| OC-139 | Custom formatter | [docs: formatters](https://opencode.ai/docs/formatters/) |
| OC-140 | Provider coverage | [ai/src/providers](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/ai/src/providers) |
| OC-141 | Local models | [docs: models](https://opencode.ai/docs/models/) |
| OC-142 | Gateways | [docs: providers](https://opencode.ai/docs/providers/) |
| OC-143 | Variants | [docs: models](https://opencode.ai/docs/models/) |
| OC-144 | Model quirks | [docs: models](https://opencode.ai/docs/models/) |
| OC-145 | Broken tool input repair | [core/src/plugin/tool-input-repair.ts](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/plugin/tool-input-repair.ts) |
| OC-146 | Per-model prompts | [core/src/plugin/system-prompt](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src/plugin/system-prompt) |
| OC-147 | Use other subscriptions | [docs: providers](https://opencode.ai/docs/providers/) |
| OC-148 | OpenCode Go and Console | [docs: console](https://opencode.ai/docs/console/) |
| OC-149 | Network and certificates | [docs: network](https://opencode.ai/docs/network/) |
| OC-150 | Context, cost and speed | [docs: cli/config](https://opencode.ai/docs/cli/config/) |
| OC-151 | Plan limits | [docs: cli/keybinds](https://opencode.ai/docs/cli/keybinds/) |
| OC-152 | OpenTelemetry | [docs: troubleshooting](https://opencode.ai/docs/troubleshooting/) |
| OC-153 | Product analytics | [core/src](https://github.com/anomalyco/opencode/blob/35d00b0cdc354bbed885f30dc0290924ee40dbfd/packages/core/src) |
| OC-154 | Policies | [docs: policies](https://opencode.ai/docs/policies/) |
| OC-155 | Managed files | [docs: config](https://opencode.ai/docs/config/) |
| OC-156 | Config from a company domain | [docs: enterprise](https://opencode.ai/docs/enterprise/) |
| OC-157 | Company identity | [opencode.ai/config.json](https://opencode.ai/config.json) |
| OC-158 | SSO, SCIM and budgets | [docs: console/budgets](https://opencode.ai/docs/console/budgets/) |
| OC-159 | Install methods | [docs: intro](https://opencode.ai/docs/) |
| OC-160 | Update | [docs: config](https://opencode.ai/docs/config/) |
| OC-161 | Download size | [release v2.7.0](https://github.com/anomalyco/opencode/releases/tag/v2.7.0) |
| OC-162 | CPU support | [docs: intro](https://opencode.ai/docs/) |
| AG-001 | Start a swarm | [swarm](https://antigravity.google/docs/swarm/) |
| AG-002 | Only the user can start one | [changelog](https://github.com/google-antigravity/antigravity-cli/blob/main/CHANGELOG.md) |
| AG-003 | Public brief per worker | [swarm](https://antigravity.google/docs/swarm/) |
| AG-004 | Shared message board | [swarm](https://antigravity.google/docs/swarm/) |
| AG-005 | Sleeping members cost nothing | [swarm](https://antigravity.google/docs/swarm/) |
| AG-006 | Verifier with a fresh context | [swarm](https://antigravity.google/docs/swarm/) |
| AG-007 | Stall monitor | [swarm](https://antigravity.google/docs/swarm/) |
| AG-008 | Coordinator stays free | [swarm](https://antigravity.google/docs/swarm/) |
| AG-009 | Model per worker | [swarm](https://antigravity.google/docs/swarm/) |
| AG-010 | Own working copy per worker | [changelog 1.5.5](https://github.com/google-antigravity/antigravity-cli/blob/main/CHANGELOG.md) |
| AG-011 | Live status row | [swarm](https://antigravity.google/docs/swarm/) |
| AG-012 | Full-screen board | [swarm](https://antigravity.google/docs/swarm/) |
| AG-013 | Progress overview | [changelog](https://github.com/google-antigravity/antigravity-cli/blob/main/CHANGELOG.md) |
| AG-014 | Graph with replay | [swarm](https://antigravity.google/docs/swarm/) |
| AG-015 | Talk to one worker | [mentions](https://antigravity.google/docs/at-mentions/) |
| AG-016 | Stop one worker | [subagents](https://antigravity.google/docs/subagents/) |
| AG-017 | Jump to approvals | [CLI reference](https://antigravity.google/docs/cli/reference/) |
| AG-018 | Pause on quota | [swarm](https://antigravity.google/docs/swarm/) |
| AG-019 | Fork a worker | [changelog](https://github.com/google-antigravity/antigravity-cli/blob/main/CHANGELOG.md) |
| AG-020 | Background subagents | [subagents](https://antigravity.google/docs/subagents/) |
| AG-021 | Custom agents | [subagents](https://antigravity.google/docs/subagents/) |
| AG-022 | Bad tool names reported | [subagents](https://antigravity.google/docs/subagents/) |
| AG-023 | Nesting limit | [subagents](https://antigravity.google/docs/subagents/) |
| AG-024 | Planner and executor pair | [models](https://antigravity.google/docs/models/) |
| AG-025 | Workflow scripts | [workflows](https://antigravity.google/docs/dynamic-workflows/) |
| AG-026 | Depth mode | [boost](https://antigravity.google/docs/boost/) |
| AG-027 | Long project team | [teamwork](https://antigravity.google/docs/teamwork/) |
| AG-028 | Honesty check | [teamwork](https://antigravity.google/docs/teamwork/) |
| AG-029 | Agent View | [agent view](https://antigravity.google/docs/cli/agent-view/) |
| AG-030 | Preview without a model call | [agent view](https://antigravity.google/docs/cli/agent-view/) |
| AG-031 | Safe inline approval | [agent view](https://antigravity.google/docs/cli/agent-view/) |
| AG-032 | Search all sessions | [agent view](https://antigravity.google/docs/cli/agent-view/) |
| AG-033 | Work survives the terminal | [agent view](https://antigravity.google/docs/cli/agent-view/) |
| AG-034 | `needs you` alerts | [agent view](https://antigravity.google/docs/cli/agent-view/) |
| AG-035 | Fork | [fork](https://antigravity.google/docs/fork/) |
| AG-036 | Rewind | [conversations](https://antigravity.google/docs/cli/conversations/) |
| AG-037 | Side question | [btw](https://antigravity.google/docs/commands/btw/) |
| AG-038 | Session clean-up | `agy help conversations` |
| AG-039 | Web view | [hub](https://antigravity.google/docs/cli/hub/) |
| AG-040 | Remote control and cloud agents | [remote control](https://antigravity.google/docs/remote-control/), [remote agents](https://antigravity.google/docs/remote-agents/) |
| AG-041 | Reviewable plan | [plan](https://antigravity.google/docs/implementation-plan/) |
| AG-042 | Comment on a line | [artifacts](https://antigravity.google/docs/artifacts/) |
| AG-043 | Approve in bulk | [artifacts](https://antigravity.google/docs/artifacts/) |
| AG-044 | Walkthrough | [walkthrough](https://antigravity.google/docs/walkthrough/) |
| AG-045 | Screenshots as evidence | [screenshots](https://antigravity.google/docs/screenshots/) |
| AG-046 | Recordings | [browser](https://antigravity.google/docs/browser/) |
| AG-047 | Diagrams in the terminal | [artifacts](https://antigravity.google/docs/artifacts/) |
| AG-048 | Diff viewer | [diff](https://antigravity.google/docs/cli/commands/diff/) |
| AG-049 | Interview first | [grill me](https://antigravity.google/docs/commands/grill-me/) |
| AG-050 | Browser check from the terminal | [browser](https://antigravity.google/docs/browser/) |
| AG-051 | Isolated browser profile | [browser](https://antigravity.google/docs/browser/) |
| AG-052 | Site permissions | [browser](https://antigravity.google/docs/browser/) |
| AG-053 | Learn from a session | [learn](https://antigravity.google/docs/commands/learn/) |
| AG-054 | No hidden memory | [learn](https://antigravity.google/docs/commands/learn/) |
| AG-055 | Timers in a session | [schedule](https://antigravity.google/docs/commands/schedule/) |
| AG-056 | Standing automations | [automation](https://antigravity.google/docs/commands/automation/) |
| AG-057 | Work until proven done | [goal](https://antigravity.google/docs/commands/goal/) |
| AG-058 | Four modes | [modes](https://antigravity.google/docs/cli/modes/) |
| AG-059 | Auto mode | [modes](https://antigravity.google/docs/cli/modes/) |
| AG-060 | Rules: deny beats ask beats allow | [permissions](https://antigravity.google/docs/permissions/) |
| AG-061 | OS sandbox | [sandbox](https://antigravity.google/docs/sandbox/) |
| AG-062 | Workers inherit limits | [subagents](https://antigravity.google/docs/subagents/) |
| AG-063 | Model and effort | [CLI reference](https://antigravity.google/docs/cli/reference/) |
| AG-064 | Models offered | [models](https://antigravity.google/docs/models/) |
| AG-065 | Usage | [CLI reference](https://antigravity.google/docs/cli/reference/) |
| AG-066 | Hooks | [hooks](https://antigravity.google/docs/hooks/) |
| AG-067 | Import from rivals | [CLI reference](https://antigravity.google/docs/cli/reference/) |
| AG-068 | Script mode | [headless](https://antigravity.google/docs/cli/headless/) |
| AG-069 | Editor protocol | [ACP](https://antigravity.google/docs/ide/extensions/acp/) |
| AG-070 | Queue or interrupt | [CLI reference](https://antigravity.google/docs/cli/reference/) |
| AG-071 | Voice | [CLI reference](https://antigravity.google/docs/cli/reference/) |
