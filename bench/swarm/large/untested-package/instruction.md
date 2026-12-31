# Write the tests for a package that has none

The package `everyday` has 24 modules that are used every day and have never had a test. Before anybody changes them, each needs one: `tests/test_<module>.py` for every module in `everyday/`, such as `tests/test_slugs.py` for `everyday/slugs.py`.

- `docs/<module>.md` says what each module does. The code is right; where you doubt it, the document tells you what is meant. **Don't change anything in `everyday/` or `docs/`.**
- Test what the document says: every function, what it gives for usual input, the limits, the special cases and the errors. A test that only calls a function proves nothing.
- We will run your tests of each module against the module as it is, where all of them have to pass, and against three versions of it with one mistake each: a limit that is off by one, a condition that is turned around, a case that is left out. The tests of a module are good when they notice at least two of the three.
- The tests of one module stand in its own file and use only `pytest` and the standard library. All of a module's tests together take less than ten seconds.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_slugs.py`.
