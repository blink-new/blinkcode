### Security

- **On macOS, Blink Code hides the variables that it was started with,** because macOS shows those of a running program to every other one, also to a command in the sandbox. Hooks and the status line no longer get variables that look like keys, unless their command line names them, as in `curl -H "$SLACK_TOKEN"`. One that fails says which it didn't get. If a script of yours needs one, name it in your settings: `"env": {"SLACK_TOKEN": "${SLACK_TOKEN}"}`.
- **What stays open on macOS:** a key that your shell exports can still be found in other programs that you started from there. So don't export keys in the start file of your shell. `blinkcode doctor` says when what started Blink Code shows some, such as `npx`. [What the sandbox covers](docs/sandbox.md).

### Fixed

- Git works in the sandbox when you give it settings in variables (`GIT_CONFIG_COUNT` and the like). Before, one of them was taken for a key and left out, and Git ended with "missing config key".
