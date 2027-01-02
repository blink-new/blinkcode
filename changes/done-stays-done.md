### Fixed

- `blinkcode -p` could say "Interrupted" and end with exit code 130 though its work was done: when a command in the background ended by itself in the very moment in which the run did.
