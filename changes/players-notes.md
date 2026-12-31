### Fixed

- A hook that doesn't work is named once in a session, in one line. Its exit code and its words are in `/doctor`. It came back whenever a setting changed, and one in the background told the model each time.
- "3 notes about your set-up" stands only on the start page, with the number that `/doctor` has. It stayed in the conversation with another number, and came again under the last answer after `--continue`.
- After `/context`, `--continue` and `/resume` opened that page again, over the conversation.
- A hook in the background ends with its session. It went on when the program itself went on, such as after `/clear` or `/resume`.
