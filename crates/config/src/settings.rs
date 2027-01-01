//! Every key of `settings.json`. The comment on a key is what the person reads about it.

use std::collections::BTreeMap;

use blinkcode_protocol::{PermissionMode, model::Effort};
use indexmap::IndexMap;
use serde_json::Value;

use crate::{
    policy::Policy,
    shape::{settings, words},
};

settings! {
    /// Settings of all levels together, or of one file.
    pub struct Settings {
        /// The model a new session starts with.
        model "model": Option<String> = Replace, Trusted;
        /// A cheaper model for small work beside the conversation, such as the next prompt in gray. It reads your
        /// last prompts and the end of the answer. Without it, it is a small one of the same maker at the same
        /// provider, or none.
        small_model "smallModel": Option<String> = Replace, Trusted;
        /// The model that thinks in plan mode. After your yes to the plan, `model` does the work.
        plan_model "planModel": Option<String> = Replace, Trusted;
        /// Models to try, in order, when the first one is not available.
        fallback_models "fallbackModels": Vec<String> = Replace, Trusted;
        /// How hard the model thinks: off, minimal, low, medium, high, xhigh or max.
        effort "effort": Option<Effort> = Replace, Trusted;
        /// The most a model may think, whoever asks for more.
        max_effort "maxEffort": Option<Effort> = Replace, Person;
        /// Send requests to models only where nothing of them is kept, as far as that can be asked for. Blink and OpenRouter count: each request asks the providers behind the gateway to keep nothing; the gateway itself isn't covered. A model on this computer needs nothing, and every other provider counts only with `keepsNothing`.
        zero_retention "zeroRetention": bool = TrueWins, Anyone;
        /// Settings for one model, by its name.
        models "models": BTreeMap<String, ModelSettings> = Join, Trusted;
        /// The models the picker shows, in this order. Empty shows all of them.
        model_picker "modelPicker": Vec<String> = Replace, Person;
        /// Places to get models from, by a name of your choice.
        providers "providers": BTreeMap<String, Provider> = Join, Person;
        /// A command that prints an API key.
        api_key_helper "apiKeyHelper": Option<String> = Replace, Person;
        /// Milliseconds until `apiKeyHelper` runs again.
        api_key_helper_ttl_ms "apiKeyHelperTtlMs": Option<u64> = Replace, Person;

        /// What tools may do.
        permissions "permissions": Permissions = Join, Anyone;
        /// What commands may touch.
        sandbox "sandbox": Sandbox = Join, Anyone;
        /// Commands to run at certain moments, by event.
        hooks "hooks": BTreeMap<String, Vec<HookGroup>> = Join, Trusted;
        /// Run no hooks at all, except the company's.
        disable_all_hooks "disableAllHooks": bool = TrueWins, Trusted;
        /// Environment variables for commands, hooks and MCP servers.
        env "env": BTreeMap<String, String> = Join, Trusted;
        /// How shell commands run.
        commands "commands": Commands = Join, Anyone;
        /// What lays out a file after an edit, by its ending, such as `"py": "black -q -"`. It gets
        /// the text on its input and prints it laid out. `$FILE` is the path. Empty is off.
        formatters "formatters": BTreeMap<String, String> = Join, Person;

        /// MCP servers, by name.
        mcp_servers "mcpServers": BTreeMap<String, McpEntry> = Join, Trusted;
        /// What is switched on and off, by kind and name. The name `*` means all others.
        enabled "enabled": Enabled = Join, Anyone;
        /// Places to install plugins from, by name.
        marketplaces "marketplaces": BTreeMap<String, Marketplace> = Join, Trusted;
        /// The exact version of each plugin a project uses, so that everybody gets the same.
        plugin_pins "pluginPins": BTreeMap<String, PluginPin> = Join, Trusted;
        /// Answers to the questions a plugin asks when it is set up.
        plugin_options "pluginOptions": BTreeMap<String, BTreeMap<String, Value>> = Join, Person;

        /// Which instruction files are read.
        instructions "instructions": InstructionSettings = Join, Anyone;
        /// Notes the agent keeps between sessions.
        memory "memory": MemorySettings = Join, Anyone;
        /// Read settings, skills, agents and instructions from `.claude` folders too.
        claude_files "claudeFiles": Option<bool> = Replace, Person;
        /// The name of the output style.
        output_style "outputStyle": Option<String> = Replace, Trusted;
        /// The language of answers, such as `japanese`.
        language "language": Option<String> = Replace, Anyone;
        /// Lines added to commits and pull requests.
        attribution "attribution": Attribution = Join, Anyone;
        /// Show the model your latest commits as an example, and the line to end one with. On unless
        /// you switch it off.
        git_instructions "gitInstructions": Option<bool> = Replace, Anyone;

        /// Limits on what is spent. The smallest limit of all levels counts.
        /// No answer may be longer than the rest of the money pays for. What is read is estimated until the
        /// provider has counted it, and a provider can ignore the longest answer it was given.
        budget "budget": Budget = Join, Anyone;
        /// When a long conversation is summarised.
        compaction "compaction": Compaction = Join, Anyone;
        /// Limits and defaults for agents started by the agent.
        agents "agents": AgentLimits = Join, Anyone;
        /// A look at finished changes by an agent that hasn't seen the work.
        review "review": ReviewSettings = Join, Anyone;
        /// How saved sessions are kept.
        sessions "sessions": Sessions = Join, Person;
        /// How Git worktrees are made.
        worktree "worktree": Worktree = Join, Trusted;

        /// How the screen looks and behaves.
        screen "screen": Screen = Join, Person;
        /// What keys do while the agent works.
        while_working "whileWorking": WhileWorking = Join, Person;
        /// Suggest the next prompt after an answer, in gray in the empty prompt. On unless you switch it off.
        prompt_suggestions "promptSuggestions": Option<bool> = Replace, Person;
        /// A command that prints the status line.
        status_line "statusLine": Option<StatusLine> = Replace, Trusted;
        /// Tips while the agent works, each at the moment when it is of use.
        tips "tips": TipSettings = Join, Anyone;
        /// New versions of the program.
        updates "updates": Updates = Join, Person;
        /// Messages shown at the start.
        announcements "announcements": Vec<String> = Join, Person;
        /// Where to send records of what happened. Nothing is sent when this is empty.
        telemetry "telemetry": Telemetry = Join, Person;

        /// Rules nobody can change.
        policy "policy": Policy = Replace, Company;
    }

    /// Settings for one model.
    pub struct ModelSettings {
        /// How hard this model thinks.
        effort "effort": Option<Effort> = Replace, Trusted;
        /// The size of the context window in tokens, when the provider doesn't say.
        context_window "contextWindow": Option<u64> = Replace, Trusted;
        /// Summarise the conversation at this many tokens.
        compact_at "compactAt": Option<u64> = Replace, Trusted;
        /// The longest answer in tokens.
        max_output_tokens "maxOutputTokens": Option<u64> = Replace, Trusted;
        /// How much answers vary. Zero is the least.
        temperature "temperature": Option<f64> = Replace, Trusted;
        /// Tell the model after a change that nothing has checked it yet. This is on unless you
        /// switch it off.
        remind_to_check "remindToCheck": Option<bool> = Replace, Trusted;
        /// What it costs you. It counts in place of every price we know.
        price "price": Price = Join, Trusted;
        /// Fields to add to each request, as the provider names them. One of ours with the same name is replaced.
        extra_fields "extraFields": BTreeMap<String, Value> = Join, Trusted;
    }

    /// Dollars for a million tokens.
    pub struct Price {
        /// Tokens sent.
        input "input": Option<f64> = Replace, Trusted;
        /// Tokens written by the model.
        output "output": Option<f64> = Replace, Trusted;
        /// Tokens read from the provider's cache. Absent, they cost what others do.
        cached_input "cachedInput": Option<f64> = Replace, Trusted;
        /// Tokens written to the provider's cache. Absent, they cost what others do.
        cache_write "cacheWrite": Option<f64> = Replace, Trusted;
    }

    /// A place to get models from.
    pub struct Provider {
        /// The name you see for it. Without one it is the name it has here.
        name "name": Option<String> = Replace, Person;
        /// Where requests go, such as `http://localhost:8000/v1`. `${NAME}` is filled in from the environment.
        base_url "baseUrl": Option<String> = Replace, Person;
        /// The form of requests: chat, responses or messages.
        protocol "protocol": Option<Protocol> = Replace, Person;
        /// The environment variable that holds the key. Never write the key itself here.
        api_key_env "apiKeyEnv": Option<String> = Replace, Person;
        /// A command that prints the key, for keys that change.
        api_key_helper "apiKeyHelper": Option<String> = Replace, Person;
        /// Milliseconds until `apiKeyHelper` runs again.
        api_key_helper_ttl_ms "apiKeyHelperTtlMs": Option<u64> = Replace, Person;
        /// The header for the key, when it isn't the usual one.
        key_header "keyHeader": Option<String> = Replace, Person;
        /// Headers sent with each request. `${NAME}` is filled in from the environment.
        headers "headers": BTreeMap<String, String> = Join, Person;
        /// A command that prints headers as JSON, for tokens that change.
        headers_helper "headersHelper": Option<String> = Replace, Person;
        /// What to add to each address behind a `?`, such as `api-version`.
        query "query": BTreeMap<String, String> = Join, Person;
        /// Fields to add to each request, as the provider names them. One of ours with the same name is replaced.
        extra_fields "extraFields": BTreeMap<String, Value> = Join, Person;
        /// What this server does in another way than others, by the name of the difference.
        compatibility "compatibility": BTreeMap<String, Value> = Join, Person;
        /// Ask the address which models it has. This is on unless you switch it off.
        list_models "listModels": Option<bool> = Replace, Person;
        /// Its models: a list of names, or what is known about each, by the name you want to type.
        models "models": IndexMap<String, ProviderModel> = Join, Person;
        /// Milliseconds to wait for the first sign of an answer. A slow computer needs more.
        start_timeout_ms "startTimeoutMs": Option<u64> = Replace, Person;
        /// This provider keeps nothing of your requests, because your contract with it says so. For `zeroRetention`.
        keeps_nothing "keepsNothing": Option<bool> = Replace, Person;
        /// How many requests it gets at the same time; the others wait. A server that answers one after the other wants 1.
        parallel "parallel": Option<u64> = Replace, Person;
        /// How many milliseconds an answer may be silent before it is asked for again.
        idle_timeout_ms "idleTimeoutMs": Option<u64> = Replace, Person;
    }

    /// What is known about a model of a provider. What is absent is asked of the provider.
    pub struct ProviderModel {
        /// The name you see for it.
        name "name": Option<String> = Replace, Person;
        /// What its provider calls it. Everywhere else it keeps the name it has here.
        id "id": Option<String> = Replace, Person;
        /// The size of the context window in tokens.
        context_window "contextWindow": Option<u64> = Replace, Person;
        /// The longest answer in tokens.
        max_output_tokens "maxOutputTokens": Option<u64> = Replace, Person;
        /// What it costs.
        price "price": Price = Join, Person;
        /// The steps of thinking it can be told. An empty list says that there are none.
        efforts "efforts": Option<Vec<Effort>> = Replace, Person;
        /// Whether it can be shown pictures.
        images "images": Option<bool> = Replace, Person;
        /// Whether it can be shown PDF files.
        pdfs "pdfs": Option<bool> = Replace, Person;
        /// Whether it can use tools. Without them it can only talk.
        tools "tools": Option<bool> = Replace, Person;
        /// Fields to add to each request to it.
        extra_fields "extraFields": BTreeMap<String, Value> = Join, Person;
    }

    /// What tools may do. A rule looks like `Bash(git status:*)` or `Read(./secrets/**)`.
    pub struct Permissions {
        /// Done without a question.
        allow "allow": Vec<String> = Join, Trusted;
        /// Always asked about.
        ask "ask": Vec<String> = Join, Anyone;
        /// Never done. A refusal at any level wins.
        deny "deny": Vec<String> = Join, Anyone;
        /// The mode a new session starts in.
        default_mode "defaultMode": Option<PermissionMode> = Replace, Trusted;
        /// Folders outside the project that may be used like the project.
        additional_directories "additionalDirectories": Vec<String> = Join, Trusted;
        /// Nobody can use the mode that never asks.
        disable_bypass "disableBypass": bool = TrueWins, Anyone;
        /// Read nothing outside the project and the folders you added, in every mode. Commands still
        /// read the system and the tools they need.
        block_reads_outside "blockReadsOutsideWorkingDirectories": bool = TrueWins, Anyone;
        /// Change no file outside the project and the folders you added, in every mode. What commands
        /// write is a matter of the sandbox.
        block_writes_outside "blockWritesOutsideWorkingDirectories": bool = TrueWins, Anyone;
        /// Nobody can use the mode in which a model judges in place of the person.
        disable_auto "disableAuto": bool = TrueWins, Anyone;
        /// What would be a question is refused, so that a session nobody watches goes on.
        deny_instead_of_prompting "denyInsteadOfPrompting": bool = TrueWins, Person;
    }

    /// What commands may touch. The system enforces it.
    pub struct Sandbox {
        /// Run commands in the sandbox. This is on unless you switch it off.
        enabled "enabled": Option<bool> = TrueCloses, Trusted;
        /// Run no command when the sandbox can't be enforced here, and none outside it. The
        /// session still starts, other than with `failIfUnavailable`.
        required "required": bool = TrueWins, Anyone;
        /// Don't start when the sandbox can't be enforced here. Where it can, commands may still
        /// ask to run outside it, other than with `required`.
        fail_if_unavailable "failIfUnavailable": bool = TrueWins, Anyone;
        /// Run sandboxed commands without a question.
        auto_allow "autoAllow": Option<bool> = FalseCloses, Trusted;
        /// Let a command that fails in the sandbox ask to run outside it. With `false` nothing
        /// runs outside, not even `excludedCommands`.
        allow_unconfined "allowUnconfined": Option<bool> = FalseCloses, Trusted;
        /// Let no command ask to run outside the sandbox. `excludedCommands` still do, other than
        /// with `"allowUnconfined": false`.
        only_excluded_leave "onlyExcludedLeave": bool = TrueWins, Anyone;
        /// Commands that run outside the sandbox: `docker` is that command alone, `docker *` is that with anything behind it.
        excluded_commands "excludedCommands": Vec<String> = Join, Trusted;
        /// More places commands may write to.
        writable "writable": Vec<String> = Join, Trusted;
        /// Places inside the project that commands may not write to.
        read_only "readOnly": Vec<String> = Join, Anyone;
        /// Places commands may not read.
        unreadable "unreadable": Vec<String> = Join, Anyone;
        /// Places that may be read although they are hidden by default.
        readable "readable": Vec<String> = Join, Trusted;
        /// Variables that commands in the sandbox don't get.
        without_variables "withoutVariables": Vec<String> = Join, Anyone;
        /// What commands may reach on the network.
        network "network": SandboxNetwork = Join, Anyone;
    }

    /// What commands may reach on the network.
    pub struct SandboxNetwork {
        /// Domains commands may reach, such as `*.crates.io`.
        allowed_domains "allowedDomains": Vec<String> = Join, Trusted;
        /// Domains commands may never reach.
        denied_domains "deniedDomains": Vec<String> = Join, Anyone;
        /// Let commands open ports on this computer and connect to them.
        local "local": Option<bool> = FalseCloses, Trusted;
        /// Unix sockets commands may use.
        unix_sockets "unixSockets": Vec<String> = Join, Trusted;
    }

    /// Hooks for calls that match.
    pub struct HookGroup {
        /// The tools or events it is for, such as `Edit|Write`. Empty means all.
        matcher "matcher": Option<String> = Replace, Trusted;
        /// What to run.
        hooks "hooks": Vec<HookHandler> = Join, Trusted;
    }

    /// One thing a hook runs.
    pub struct HookHandler {
        /// The kind: command, http, prompt, agent or mcp_tool.
        kind "type": HookKind = Replace, Trusted;
        /// The command line, or the program when `args` is there.
        command "command": Option<String> = Replace, Trusted;
        /// Arguments. With them no shell is used.
        args "args": Option<Vec<String>> = Replace, Trusted;
        /// The shell: bash or powershell.
        shell "shell": Option<String> = Replace, Trusted;
        /// Where an http hook is sent.
        url "url": Option<String> = Replace, Trusted;
        /// Headers of an http hook.
        headers "headers": BTreeMap<String, String> = Replace, Trusted;
        /// Environment variables that may be used in headers.
        allowed_env_vars "allowedEnvVars": Vec<String> = Replace, Trusted;
        /// What a prompt or agent hook asks.
        prompt "prompt": Option<String> = Replace, Trusted;
        /// The model for a prompt or agent hook.
        model "model": Option<String> = Replace, Trusted;
        /// The MCP server of an mcp_tool hook.
        server "server": Option<String> = Replace, Trusted;
        /// The tool of an mcp_tool hook.
        tool "tool": Option<String> = Replace, Trusted;
        /// The input of an mcp_tool hook.
        input "input": Option<Value> = Replace, Trusted;
        /// A permission rule. The hook runs only for calls it matches.
        condition "if": Option<String> = Replace, Trusted;
        /// Seconds until it is stopped.
        timeout "timeout": Option<u64> = Replace, Trusted;
        /// Don't wait for it.
        run_async "async": bool = Replace, Trusted;
        /// Don't wait for it, and wake the agent when it ends with code 2.
        async_rewake "asyncRewake": bool = Replace, Trusted;
        /// `block` stops the action when the hook itself fails.
        on_failure "onFailure": Option<String> = Replace, Trusted;
        /// What the screen shows while it runs.
        status_message "statusMessage": Option<String> = Replace, Trusted;
        /// Run it only the first time.
        once "once": bool = Replace, Trusted;
    }

    /// How shell commands run.
    pub struct Commands {
        /// Milliseconds until a command moves to the background, where it goes on. The model can ask for
        /// another limit.
        timeout_ms "timeoutMs": Option<u64> = Replace, Trusted;
        /// How many characters of output the model gets.
        max_output "maxOutput": Option<u64> = Replace, Anyone;
        /// The shell for commands you type after `!`: `bash`, `zsh`, `sh`, or another that reads their
        /// language.
        shell "shell": Option<String> = Replace, Person;
    }

    /// An MCP server, in the form `.mcp.json` uses.
    pub struct McpEntry {
        /// How to talk to it: stdio, http or sse.
        transport "type": Option<Transport> = Replace, Trusted;
        /// The program to start.
        command "command": Option<String> = Replace, Trusted;
        /// Its arguments.
        args "args": Vec<String> = Replace, Trusted;
        /// Its environment variables.
        env "env": BTreeMap<String, String> = Replace, Trusted;
        /// The folder it starts in.
        cwd "cwd": Option<String> = Replace, Trusted;
        /// Its address.
        url "url": Option<String> = Replace, Trusted;
        /// Headers sent to it.
        headers "headers": BTreeMap<String, String> = Replace, Trusted;
        /// A command that prints headers as JSON.
        headers_helper "headersHelper": Option<String> = Replace, Trusted;
        /// Settings for its sign-in.
        oauth "oauth": Option<Value> = Replace, Trusted;
        /// Milliseconds until a call is stopped. A number below 1,000 is seconds.
        timeout "timeout": Option<u64> = Replace, Trusted;
        /// Milliseconds it may take to start. A number below 1,000 is seconds.
        startup_timeout "startupTimeout": Option<u64> = Replace, Trusted;
        /// The only tools to take from it.
        enabled_tools "enabledTools": Option<Vec<String>> = Replace, Trusted;
        /// Tools to leave out.
        disabled_tools "disabledTools": Vec<String> = Replace, Trusted;
        /// Give the model all its tools from the start.
        always_load "alwaysLoad": bool = Replace, Trusted;
    }

    /// What is switched on and off. A person's `off` beats a project's `on`.
    pub struct Enabled {
        /// Skills.
        skills "skills": BTreeMap<String, Switch> = Join, Trusted;
        /// Agents.
        agents "agents": BTreeMap<String, Switch> = Join, Trusted;
        /// Custom commands.
        commands "commands": BTreeMap<String, Switch> = Join, Trusted;
        /// Output styles.
        output_styles "outputStyles": BTreeMap<String, Switch> = Join, Trusted;
        /// MCP servers.
        mcp_servers "mcpServers": BTreeMap<String, Switch> = Join, Trusted;
        /// Plugins, as `name@marketplace`.
        plugins "plugins": BTreeMap<String, Switch> = Join, Trusted;
    }

    /// A place to install plugins from.
    pub struct Marketplace {
        /// `owner/repo`, a Git address or a folder.
        source "source": Option<Value> = Replace, Trusted;
        /// Look for new versions by itself.
        auto_update "autoUpdate": bool = Replace, Trusted;
    }

    /// The exact version of a plugin.
    pub struct PluginPin {
        /// The Git commit.
        commit "commit": Option<String> = Replace, Trusted;
        /// The hash of its files.
        sha256 "sha256": String = Replace, Trusted;
    }

    /// Which instruction files are read.
    pub struct InstructionSettings {
        /// More files to read. A pattern such as `docs/*.md` is fine.
        extra "extra": Vec<String> = Join, Trusted;
        /// Files to skip, as patterns.
        exclude "exclude": Vec<String> = Join, Anyone;
        /// The most bytes taken from one file.
        max_file_bytes "maxFileBytes": Option<u64> = Replace, Person;
        /// The most bytes of all files together.
        max_total_bytes "maxTotalBytes": Option<u64> = Replace, Person;
    }

    /// Notes the agent keeps between sessions.
    pub struct MemorySettings {
        /// Keep and read notes. This is on unless you switch it off.
        enabled "enabled": Option<bool> = FalseCloses, Anyone;
        /// The folder for notes.
        directory "directory": Option<String> = Replace, Person;
    }

    /// Lines added to commits and pull requests. Empty text adds nothing.
    pub struct Attribution {
        /// Added to commit messages.
        commit "commit": Option<String> = Replace, Anyone;
        /// Added to descriptions of pull requests.
        pull_request "pullRequest": Option<String> = Replace, Anyone;
    }

    /// Limits on what is spent, in dollars.
    pub struct Budget {
        /// One session, its agents included.
        session_usd "sessionUsd": Option<f64> = Smallest, Anyone;
        /// One day.
        day_usd "dayUsd": Option<f64> = Smallest, Anyone;
        /// One month.
        month_usd "monthUsd": Option<f64> = Smallest, Anyone;
        /// The most model calls in one turn.
        turn_steps "turnSteps": Option<u64> = Smallest, Anyone;
    }

    /// When a long conversation is summarised.
    pub struct Compaction {
        /// Summarise by itself when the context is nearly full.
        auto "auto": Option<bool> = Replace, Anyone;
        /// How full the context gets first, in percent.
        at_percent "atPercent": Option<u64> = Replace, Anyone;
        /// What a summary should keep.
        instructions "instructions": Option<String> = Replace, Anyone;
    }

    /// Limits and defaults for agents started by the agent.
    pub struct AgentLimits {
        /// How many run at the same time.
        parallel "parallel": Option<u64> = Smallest, Anyone;
        /// How deep agents may start agents.
        depth "depth": Option<u64> = Smallest, Anyone;
        /// The model they use when nothing else says.
        model "model": Option<String> = Replace, Trusted;
        /// How hard they think.
        effort "effort": Option<Effort> = Replace, Trusted;
        /// Ask before starting more than this many at once.
        ask_above "askAbove": Option<u64> = Smallest, Anyone;
    }

    /// A look at finished changes by an agent that hasn't seen the work.
    pub struct ReviewSettings {
        /// After which turns that changed files. Empty leaves it to the profile of the model.
        when "when": Option<ReviewWhen> = Replace, Trusted;
        /// The model that reviews. Empty is the one that did the work.
        model "model": Option<String> = Replace, Trusted;
    }

    /// How saved sessions are kept.
    pub struct Sessions {
        /// Days until an unused session is deleted. Empty keeps them all.
        keep_days "keepDays": Option<u64> = Replace, Person;
        /// Save what files were like, so that changes can be undone.
        undo "undo": Option<bool> = Replace, Person;
        /// The most disk space for undo, in megabytes.
        undo_megabytes "undoMegabytes": Option<u64> = Replace, Person;
    }

    /// How Git worktrees are made.
    pub struct Worktree {
        /// `fresh` starts from the remote's main branch, `head` from where you are.
        base "base": Option<String> = Replace, Trusted;
        /// Large folders to link instead of copying, such as `node_modules`.
        link "link": Vec<String> = Join, Trusted;
        /// Check out only these folders.
        only "only": Vec<String> = Join, Trusted;
        /// Where they are made: a folder of yours, which gets one for each project. Without it that
        /// is beside the project, in `<project>-worktrees`.
        folder "folder": Option<String> = Replace, Person;
    }

    /// How the screen looks and behaves.
    pub struct Screen {
        /// The colors: `auto`, or the name of a theme.
        theme "theme": Option<String> = Replace, Person;
        /// How keys work in the prompt: normal or vim.
        editor_mode "editorMode": Option<EditorMode> = Replace, Person;
        /// Use the whole window. Off keeps to the terminal's own scrollback.
        full_screen "fullScreen": Option<bool> = Replace, Person;
        /// How much is shown: normal, verbose or focus.
        view "view": Option<View> = Replace, Person;
        /// Hold everything still.
        reduced_motion "reducedMotion": Option<bool> = Replace, Person;
        /// Start with plain lines for a screen reader, as `--plain` does.
        screen_reader "screenReader": Option<bool> = Replace, Person;
        /// Show all the time what each answer and the session cost. `/usage` always says it.
        cost "cost": Option<bool> = Replace, Person;
        /// Use the mouse. Off leaves it to the terminal, for marking text its own way.
        mouse "mouse": Option<bool> = Replace, Person;
        /// Rows that the mouse wheel moves for each event of the terminal. Empty is 3, and 1 in Ghostty, which sends
        /// three events for each notch.
        wheel_rows "wheelRows": Option<u64> = Replace, Person;
        /// Copy text when it is selected with the mouse.
        copy_on_select "copyOnSelect": Option<bool> = Replace, Person;
        /// The widest a line of an answer gets, in columns.
        prose_width "proseWidth": Option<u64> = Replace, Person;
        /// Tell you when a turn ends or a question waits: auto, bell, desktop or off.
        notify "notify": Option<Notify> = Replace, Person;
        /// Name the terminal's window after the folder, and say there when you are needed.
        terminal_title "terminalTitle": Option<bool> = Replace, Person;
        /// Leave files that Git ignores out of the `@` list. On unless you switch it off.
        respect_gitignore "respectGitignore": Option<bool> = Replace, Person;
    }

    /// Tips while the agent works.
    pub struct TipSettings {
        /// On unless you switch them off.
        enabled "enabled": Option<bool> = Replace, Person;
        /// Tips of a project, one sentence each. They take turns, beside the built-in ones.
        of_project "ofProject": Vec<String> = Join, Trusted;
        /// Tips of your own.
        own "own": Vec<OwnTip> = Join, Person;
        /// A JSON file with more of them: a list, or an object with `tips` and `label`.
        file "file": Option<String> = Replace, Person;
        /// Stands before your own tips, in place of `Tip`.
        label "label": Option<String> = Replace, Person;
        /// Leave out the built-in ones.
        only_own "onlyOwn": Option<bool> = Replace, Person;
    }

    /// A tip of your own.
    pub struct OwnTip {
        /// One sentence.
        text "text": String = Replace, Person;
        /// Its name, for counting. Without it, the text counts.
        id "id": Option<String> = Replace, Person;
        /// Sessions it rests after it was shown.
        cooldown_sessions "cooldownSessions": Option<u64> = Replace, Person;
        /// The highest one comes first. It can be less than zero.
        priority "priority": Option<Value> = Replace, Person;
    }

    /// What keys do while the agent works.
    pub struct WhileWorking {
        /// What Enter does with a message: `steer` sends it into the work, where it is read at the next step, and
        /// `queue` keeps it for after this turn. Tab does the other one. Ctrl+Enter sends at once.
        enter "enter": Option<EnterDoes> = Replace, Person;
    }

    /// The line under the prompt: ready parts, or a command that prints it.
    pub struct StatusLine {
        /// The command line.
        command "command": String = Replace, Trusted;
        /// Ready parts in their order, such as `folder`, `branch` and `cost`. `/statusline` lists
        /// them. A command comes before them.
        parts "parts": Vec<String> = Replace, Trusted;
        /// Empty columns on the left and right.
        padding "padding": Option<u64> = Replace, Trusted;
        /// Seconds between runs. Empty runs it after each answer.
        refresh_seconds "refreshSeconds": Option<u64> = Replace, Trusted;
    }

    /// New versions of the program. Nothing installs itself.
    pub struct Updates {
        /// Look for a new version and tell you.
        check "check": Option<bool> = Replace, Person;
        /// Which versions to follow: stable or latest.
        channel "channel": Option<Channel> = Replace, Person;
        /// Stay on exactly this version, such as `0.4.2`.
        version "version": Option<String> = Replace, Person;
    }

    /// Records for a company's own collector, over OpenTelemetry.
    pub struct Telemetry {
        /// The address of the collector.
        endpoint "endpoint": Option<String> = Replace, Person;
        /// Headers sent to it.
        headers "headers": BTreeMap<String, String> = Join, Person;
        /// A command that prints headers as JSON.
        headers_helper "headersHelper": Option<String> = Replace, Person;
        /// Include what was typed and answered. Off unless you switch it on.
        content "content": bool = Replace, Person;
    }
}

words! {
    /// Whether something is used, and by whom.
    pub enum Switch {
        /// The person and the model can use it.
        #[default]
        On = "on",
        /// The model sees the name without the description.
        NameOnly = "name-only",
        /// Only the person can start it.
        PersonOnly = "person-only" | "user-only" | "user-invocable-only",
        /// Nobody can use it, and the model never hears of it.
        Off = "off",
    }

    /// Which changes a fresh agent looks at.
    pub enum ReviewWhen {
        #[default]
        Always = "always",
        /// Not a small one whose tests or build passed after the last edit.
        Large = "large",
        Never = "never",
    }

    /// The form of requests to a provider.
    pub enum Protocol {
        #[default]
        Chat = "chat" | "chat-completions",
        Responses = "responses",
        Messages = "messages",
    }

    /// How to talk to an MCP server.
    pub enum Transport {
        #[default]
        Stdio = "stdio",
        Http = "http" | "streamable-http" | "streamableHttp",
        Sse = "sse",
    }

    /// What a hook runs.
    pub enum HookKind {
        #[default]
        Command = "command",
        Http = "http",
        Prompt = "prompt",
        Agent = "agent",
        McpTool = "mcp_tool",
    }

    /// How keys work in the prompt.
    pub enum EditorMode {
        #[default]
        Normal = "normal",
        Vim = "vim",
    }

    /// How much is shown.
    pub enum View {
        #[default]
        Normal = "normal" | "default",
        Verbose = "verbose",
        Focus = "focus",
    }

    /// What Enter does with a message while the agent works.
    pub enum EnterDoes {
        #[default]
        Steer = "steer",
        Queue = "queue",
    }

    /// How the program calls for attention.
    pub enum Notify {
        #[default]
        Auto = "auto",
        Bell = "bell",
        Desktop = "desktop",
        Off = "off",
    }

    /// Which versions to follow.
    pub enum Channel {
        #[default]
        Stable = "stable",
        Latest = "latest",
    }
}
