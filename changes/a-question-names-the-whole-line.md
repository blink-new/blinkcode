### Changed

- A question about a line with several commands says all that matters in it, the most serious first: "This command runs Python code and changes assets". Before, `touch a && rm -rf src` gave the `touch` as its reason. When one part has to run outside the sandbox, the question says what else would run there with it.
- Above the command stands what the agent says it is for, in quotes, when the agent has said it.

### Security

- More letters that nobody can see, such as a mark that turns text around or a letter without a shape, are written out as `<U+200F>` in a command, and a command that holds one is always asked about.
