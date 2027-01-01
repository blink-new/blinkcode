### Security

- **A yes to the network opens the host a command needs, and nothing else.** Before, `npm install` ran outside the sandbox after your yes, so the script of a package could read your keys. Now it stays inside, and only its registry opens. Rules you have saved, such as `Bash(npm install:*)`, keep working and now mean the same.
- What only works outside the sandbox and would start code of the project there, such as `git push` with a `pre-push` hook or `npm publish`, asks you each time. The question names the hook, and Enter means no. Your yes to `docker compose up` can last, as long as its files stay the same.
- `git push` to a repository in the project runs in the sandbox. Before, a hook that a command had put there ran outside.
- With a folder of the project in your `PATH`, as with direnv or a virtual environment, a command in the sandbox could put its own `git` there, and `git push` ran it outside. What the agent runs outside is no longer looked for in folders that commands can write to.
- **For companies:** `sandbox.allowUnconfined: false` and `sandbox.required: true` keep every command in the sandbox, and no longer keep it offline, because a yes can open a host there, and full access opens all of them. To keep commands offline as before, set both `sandbox.allowUnconfined: false` (or `sandbox.required: true`) and `sandbox.network.deniedDomains: ["*"]`.
- `sandbox.network.allowedDomains` in a file of a project opens nothing any more. It counts in your own settings.
- A saved `Bash(curl:*)` no longer reaches devices in your own network without a question.

### Added

- `Bash(network:example.com)` in your rules opens a host for every command, and `Bash(network:localhost:5432)` a port of this computer.

### Changed

- A server that the agent has started is reached without a question.
- "Don't ask again" covers a folder of the project after a change in it, and `npx tsc` with any words after it.
- When a command fails because a host was closed, the question names that host, and after a yes the command starts again.
