### Changed

- With `-p`, commands answer in words: `/status`, `/skills`, `/mcp`, `/agents`, `/hooks`, `/permissions`, `/changelog`, `/config` and `/help`. In a session that goes on, `/rename`, `/export`, `/model` and `/effort` work too, and `/plan` plans first. A command that needs the screen, or that doesn't exist, says so in one sentence with exit code 2. Because the words of such a run can come from somebody else, `/config` changes only how things look there, and `/export` makes only a new file in the folder of the run.

### Fixed

- `blinkcode "/context"` opens the page. Before, a command that was given with the start was sent to the model as a prompt, and cost money. The same holds for all other commands.
- A skill whose folder has another name than its head is found by both names on the screen, too.
