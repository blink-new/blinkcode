### Added

- `/status` says how long the last answer took: until the connection, the first word and the end, with the id under which the provider knows the call. The session file has it for every call.
- When nothing comes back for three seconds, the screen says what it waits for: "Connecting to Blink for 4s", or "Sent to Blink, nothing back for 4s".

### Fixed

- An error of a gateway that holds a web page is told in words.
- `/logout` reaches a model of Blink that only stands in for another one.
