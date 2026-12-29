- **A test ends what `stored-form` asks:** lay a value of the version before in
  `tests/stored/<the type's path with dots>.json` of any package, or several in a `.jsonl` beside it, one a line, and name
  that file in a test which reads it by the program's own reader. `co` holds each text against the type as it was: it has to
  lack what the change needs, or have what it takes away. Those of a commit take 1 MB at most. `co pr link` then lists the
  change among what to look at by hand.
- **`stored-unprovable` asks about what no such test can show:** a change of an `untagged` type or of one with a `flatten`
  field. `lints.toml` sets it apart from `stored-form`: with `refuse` there and `ask` here, `stored-form` refuses only what
  its author can end by a test.
- **`stored-form` asks only about what a reader of older data does not survive.** What the version before cannot read of the
  newer one is no longer named.
- **`stored.toml` at the top of a project tells what no other version reads:** a `[[socket]]` with the `trait` that names
  what goes over it, or a `[[named]]` with a `type` and `by`, the constant in the name of its file. A line counts from the
  next change on, a number only where the change gives it another value, and a digest only for the files that its build
  script reads.
- **Each project is read anew once,** since the index holds more.
