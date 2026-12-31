# Give a package its type hints

The package `workshop` has 72 modules, good tests, and not a single type hint. People who use it want their editor and `mypy` to tell them what a function takes and gives. Give every module its hints.

- `docs/<module>.md` says what each module does and of which kind everything is.
- Every function and method gets hints for all it takes and gives, the private ones too, and so does what needs one inside. `python -m mypy --strict workshop/<module>.py` finds nothing any more.
- **As wide as the code allows for what is taken, as exact as possible for what is given back.** What is only gone through is an `Iterable`; what has a length or is read at a place, a `Sequence`; a dict that is only read, a `Mapping`. So somebody with a `list[tuple[int, int]]` can give it where points of floats are wanted. What comes back is the very type: `list[str]`, not `Sequence[str]`; a tuple with exactly its parts; `| None` where there can be none.
- Whoever uses a module wrongly hears of it: a text in place of a number, one argument too few, or a result used that may be `None`.
- No ways out: no `Any`, no `cast`, no `type: ignore`, no `TYPE_CHECKING`.
- **Nothing changes in what the code does.** The tests stay as they are and pass. Where the checker can't follow, write the same thing in another way.

Each module stands by itself: none uses another one. Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_segments.py`. Python is 3.13, and `mypy` is installed.
