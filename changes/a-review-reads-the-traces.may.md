- **A reviewer can be asked about each trace from a command, a route or a duty to a function that the change touches.** With
  `[traces]` in `questions.toml`, `co pr diff` and `co verdict` without a decision print the traces and one question about
  each, at most `most` of them, the functions with few entry points first. Two reviewers get different ones while there are
  some left. The findings file answers under `traces`, and a later head asks again only where the function's own code is
  new.
- **The author says which functions got stricter:** `co pr link` lists the changed functions that something reaches and takes
  `"stricter"` beside `"answers"`; the traces then lead to those alone.
- **With `[ways]` the author is asked about the shortest ways up that no test goes through.** Both need the index that
  `co callers` reads; without it nothing is asked. An older `co` refuses both keys: add them once every machine runs this one.
