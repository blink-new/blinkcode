### Fixed

- When a session goes on, a long prompt, answer or plan is there in full. Only its beginning was, and going back to such a prompt put a shortened one into the line.
- The words for the model about a command you ran with `!` no longer stand there as a prompt of yours when a session goes on.
- A question that comes while you write takes its numbers, too. They went into the prompt for as long as something stood there. Now they answer once the question has stood there for two seconds without a key, and your words stay.
- Between two questions of one step the screen no longer jumps back to the conversation for a moment.
- The row that says what goes on is calm: a word stands for at least a second, and of what the model thinks it shows finished sentences, each long enough to be read.
- A short message such as "Copied the selection" no longer covers what goes on and how to stop it.
- A command that is over in less than a second no longer pushes the conversation up and lets it fall again, and nothing else does while a turn works.
- The list of calls (`ctrl+o`, then `l`) shows the last call, which it opens with.
- In a window of fewer than 30 rows, as most begin with 24, all but six rows are for the conversation. Half of them were.
- A change you are asked about stands there whole when it fits into the window: it goes before what was said and our sentence about the mode, and never before the reason of a rule or a hook. All of it, with every reason, is one key away: `ctrl+o`.
- A command that failed shows the line that names the error and what stands around it, in at most three rows. It showed the end of its output, often a stack trace and blank rows.
- A file that is read in pieces says which lines each time, and the page of a command (`ctrl+o`) opens at its end, where the result stands.
- After going back to a prompt where no file had changed, it no longer says "0 files are back".
