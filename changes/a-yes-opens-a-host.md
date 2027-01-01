### Security

- **A yes to the network opens the host a command needs, and nothing else.** Before, `npm install` ran outside the sandbox after your yes, so the script of a package could read your keys. Now it stays inside, and only its registry opens. Rules you have saved, such as `Bash(npm install:*)`, keep working and now mean the same.
- What only works outside the sandbox and would start code of the project there, such as `git push` with a `pre-push` hook or `npm publish`, asks you each time. The question names the hook, and Enter means no. Your yes to `docker compose up` can last, as long as its files stay the same.
- `git push` to a repository in the project runs in the sandbox. Before, a hook that a command had put there ran outside.
- With a folder of the project in your `PATH`, as with direnv or a virtual environment, a command in the sandbox could put its own `git` there, and `git push` ran it outside. What the agent runs outside is no longer looked for in folders that commands can write to.
- **For companies:** `sandbox.allowUnconfined: false` and `sandbox.required: true` keep every command in the sandbox, and no longer keep it offline, because a yes can open a host there, and full access opens all of them. To keep commands offline as before, set both `sandbox.allowUnconfined: false` (or `sandbox.required: true`) and `sandbox.network.deniedDomains: ["*"]`.
- `sandbox.network.allowedDomains` in a file of a project opens nothing any more, and no rule such as `Bash(network:example.com)` there does, also when you trust the project. Both count in your own settings. A project can still refuse a host.
- A rule for a command that only a file of the project brings, such as `Bash(curl https://example.com/:*)`, opens the host that it names, for that command alone. For another host, or with a script beside it, you are asked. With a rule of your own you are asked about a script beside it only where a file with keys, such as `.env`, lies in the project. Package managers reach their own registry, or the one in your `~/.npmrc`, without a question.
- When a rule is there for a command and isn't enough, the question says which rule and what allows it. So does the refusal in a run with `-p`.
- A saved `Bash(curl:*)` no longer reaches devices in your own network without a question.

### Added

- `Bash(network:example.com)` in your rules opens a host for every command, and `Bash(network:localhost:5432)` a port of this computer.

- `WebFetch(domain:example.com)` in your own settings opens that host for commands too, as in Claude Code. Under `deny` it closes the host for them, also when a script names it. In a file of a project, `allow` is for the tool alone.

### Changed

- A server that the agent has started is reached without a question.
- "Don't ask again" covers a folder of the project after a change in it, and `npx tsc` with any words after it.
- When a command fails because a host was closed, the question names that host, and after a yes the command starts again.
