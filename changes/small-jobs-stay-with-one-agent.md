### Changed

- With its plan, a swarm says what one agent alone would take for the same job, in time and money. When the swarm isn't clearly sooner, `blinkcode swarm --yes` leaves the job to one agent and starts nothing; `--anyway` starts it all the same.

### Fixed

- What a swarm says names commands that work, each with its session, such as `blinkcode swarm --apply --resume …`. Before, it named `/swarm apply` and others, which the screen doesn't know.
