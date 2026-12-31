### Fixed

- What you are writing to the main agent stays in its own prompt when you look at another agent, and is never sent to that one. The same goes for messages that come back unread.
- Messages queued for the main agent are only shown and taken back in its conversation. In the conversation of another agent, Tab no longer queues your message for the main one.
- After you stop the work, a queued message is never sent by itself later. It goes back into the empty prompt, or is saved as a draft for Ctrl+S when you are writing something else.
- A click on `/diff` or another command on the screen leaves what you are writing alone, with its pictures.
- Enter right after typing in the list of sessions or files takes what fits those words, and never what the list showed before.
- `/resume` and `/fork` no longer stop a command of yours that you started while they were looking for the session.
- With the list of agents over the list of models, Enter goes to the one you see.
- A paste in `/search` or in the search of your earlier prompts goes into that search.
- A long file on the page of `/diff` can be read to its end with PgDn or the wheel, and the mark follows.
- A search in the output of a command stays quick in very long lines.
- Ctrl+C in the search of your earlier prompts brings back what you were writing.
