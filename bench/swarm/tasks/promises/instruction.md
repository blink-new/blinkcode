# Turn six stores from callbacks to promises

Each of the six classes in `stores` keeps one kind of thing on a disk, and takes callbacks. Turn them into classes whose methods give promises, all by the same rules; no method takes a callback any more. The disk itself stays as it is: `disk.read(name, callback)` and `disk.write(name, text, callback)`, both with an error first.

1. `load(id)` gives the thing. An error of the disk is passed on as it is; also one that the disk throws at once. What can't be read as JSON is an `Error` with the message `<kind> <id> is damaged` (such as `note 5 is damaged`) and the first error as `cause`.
2. `save(id, thing)` gives nothing. Without the field named below, or with one of another type, it is a `TypeError` with the message `<field> must be a <type>` and nothing is written.
3. `loadMany(ids)` takes any iterable, reads all at the same time and gives them in the order of the ids; one failure is a failure of all.
4. `update(id, change)` loads, puts the changed fields in, saves, and gives the changed thing. Several updates of one id at the same time are done one after the other, so that none is lost, also when one of them fails.
5. All four take `{ signal }` as last argument. When it is aborted, the promise is rejected with `signal.reason`; when it was aborted before, the disk isn't asked at all.
They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `stores/notes.js`

The class is `Notes`, its names on the disk are `note:<id>`, and the field that every note must have is `text`, a string.

## `stores/tasks.js`

The class is `Tasks`, its names on the disk are `task:<id>`, and the field that every task must have is `title`, a string.

## `stores/contacts.js`

The class is `Contacts`, its names on the disk are `contact:<id>`, and the field that every contact must have is `phone`, a string.

## `stores/albums.js`

The class is `Albums`, its names on the disk are `album:<id>`, and the field that every album must have is `artist`, a string.

## `stores/scores.js`

The class is `Scores`, its names on the disk are `score:<id>`, and the field that every score must have is `points`, a number.

## `stores/labels.js`

The class is `Labels`, its names on the disk are `label:<id>`, and the field that every label must have is `color`, a string.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/notes.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
