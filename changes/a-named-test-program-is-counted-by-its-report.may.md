- **`report` in a row of `tests.toml`** counts the tests of a program by the file that it writes, and no longer by its last
  line: `report = { form = "junit", words = ["--junitxml={report}"] }` for pytest. The form `jest` is that of jest and
  vitest. It holds for a run on another machine whose command starts the program itself; a run here, and one behind a
  script of a package, are counted by `summary`, `number` or `each` as before, so the row keeps them.
