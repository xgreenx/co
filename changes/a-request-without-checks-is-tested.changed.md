- **A pull request at whose last commit GitHub runs no check, and requires none, merges once its tests passed on this
  computer:** `co run add` runs them, over exactly the files of that commit, as before `co change merge`. Before, it
  merged untested. `co pr state` has a line `tests:` with the runs, or with what is missing and the command for it. It
  holds where `approvals.toml` has a row `[[gate.merge.tested]]` for the repository, or the one with `repo = "*"`.
  Without a row it merges as before, and `co pr state` and `co change merge` say that no test was asked. The owner may
  merge it all the same by their button.
- **What the lints find in a change without a pull request reaches its author,** once for each commit, with the question
  of each lint. Before, they heard only of what a lint refuses. For a pull request `co pr link` tells it, as before.
