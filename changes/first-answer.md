### Added

- `--debug` says for every request where its time goes: until the server is reached, until the connection is encrypted, until the request is sent, and until the first answer.

### Changed

- The first answer of a session comes sooner: the connection to the model is opened at the start, and again when you come back to the terminal, so Enter doesn't wait for it.
- Requests to Blink go packed, which makes them about a fifth as long. On a slow line the first answer comes sooner.

### Fixed

- When a connection isn't ready after 0.6 seconds, a second one is tried beside it, and the quicker one carries the request.
- A request whose connection stands still before all of it is sent goes out over a second connection after two seconds. It still arrives whole, and is paid, once.
