# `workshop.bowling`

`Bowling()` counts one person's game: `roll(pins)`; `frames()` lists the sums after each frame that can be counted already; `score()` is the last of them, or 0; `is_over`; `frame` is the number of the frame that the next ball belongs to (1 to 10, `None` when it is over). A strike counts the next two balls, a spare the next one; the tenth frame has a third ball after a strike or a spare. More pins than stand, fewer than 0, what is no whole number, and a ball after the end are errors. `best_possible()` is the highest score that can still be reached.

Pins, points and frames are whole numbers. There is no frame when the game is over.
