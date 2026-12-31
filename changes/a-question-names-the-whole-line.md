### Changed

- A question about a line with several commands says all that matters in it, the most serious first: "This command runs Python code and changes assets". Before, `touch a && rm -rf src` gave the `touch` as its reason. When one part has to run outside the sandbox, the question says what else would run there with it.
- Above the command stands what the agent says it is for, in quotes, when the agent has said it.
