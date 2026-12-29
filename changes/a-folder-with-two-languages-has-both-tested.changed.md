- **A merge asks for the tests of each language in a folder.** Where one folder held projects of two languages that `co` has
  no command for, the refusal named one of them. A row `[[gate.merge.tested]]` with a `folder` now stands for the language
  that its `run` tests, and no longer hides another one there. A `run` whose program tells no language, as `make test`, and
  an empty one still stand for the whole folder. So does a script started by its own name, `./test.py`, where
  `python3 test.py` stands for Python alone. A package with a lock file of npm starts by `npm test`, also below another
  lock file.
