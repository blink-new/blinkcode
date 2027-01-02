### Fixed

- At an empty prompt Blink Code does nothing. When the list of models couldn't be fetched, it asked every provider and every model server on your computer again, five times in the first minute, and it looked every two seconds for a server that wasn't running. Now it asks at the start and when you open `/model`, and looks for such a server when you come back to the terminal.
- A card that came in the first second, such as “Blink can't be reached”, kept the screen busy for as long as it was open. It sleeps now.
- A session that started without a network fetches the list of models after the first answer.
