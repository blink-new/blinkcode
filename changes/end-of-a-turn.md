### Changed

- A turn ends quietly. The row at its end is there when a check passed or failed, or when the answer claims one that nobody ran. "Nothing was run to check this" is gone.
- Beside each check stands its own time, and no longer the time of the whole turn.
- What the program and your hooks tell the model stays out of the conversation. `/view verbose` shows it, and so does `/hooks`.

### Fixed

- An agent that is not needed any more, such as the reviewer when you go on writing, also ends on the screen. Before, it stood there as "no answer for 14m", and no key could stop it.
- In the list of agents, the first `ctrl+x` says that the second one stops the agent.
- A check that failed only because of how it was started is gone from the end of the turn when the same tests passed in another way.
- Without a network the whole reason stands in the conversation after two quick tries, and stays there when you stop.
