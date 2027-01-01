### Changed

- A model from `/model` and a level from `/effort` also count for new sessions, and the answer says so. What `--model` and `--effort` say stays with that session. The last row of `/effort` takes the level out again.
- When the provider of the model you chose is no longer connected, or Blink no longer has the model, a new session at the screen uses the default model and says why before anything is sent. Without anybody at the screen the start fails, and nothing is sent.
