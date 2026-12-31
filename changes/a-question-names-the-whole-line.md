### Changed

- A question about a line with several commands says all that matters in it, the most serious first: "This command runs Python code and changes assets". Before, `touch a && rm -rf src` gave the `touch` as its reason. When one part has to run outside the sandbox, the question says what else would run there with it.
- Above the command stands what the agent says it is for, in quotes, when the agent has said it.

### Security

- Every letter that nobody can see is written out in a command, as in `<U+200F>`, and a command that holds one is always asked about. Which letters those are comes from Unicode and no longer from a list of ours. Emoji and scripts that need such letters read as before.
