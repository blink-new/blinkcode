### Fixed

- `blinkcode help`, `blinkcode help <command>` and `blinkcode version` print what they say and end, also without a sign-in. Before, "help" went to the model as a prompt.
- A single word such as `blinkcode setup` isn't sent by itself any more: it waits in the prompt for your Enter. Names from other agents, such as `resume` or `exec`, say what does it here.
