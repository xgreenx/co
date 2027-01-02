- **A separate reader holds a large or risky row against the owner's words before anybody takes it.** It works with `asks_word = true` in
  `build/routing.toml` and the table `[order]` in `build/reader.toml`.
  - It reads each row that an order is behind and that has `points` or more, that names a path whose changes a security auditor reviews, or
    that names a path of `[order.seen]`, by repository. A row whose text changes is read again.
  - It is one call to a model without a tool, for `dollars` at the most, out of `dollars_a_day`. After two tries without an answer the row
    goes on, and its lead hears that nobody read it.
  - Whoever gave the word on the row hears what it found, each with the owner's sentence. `co decision word P-0001 --otherwise "f1: <what
    comes instead>; why: <why>"` makes it a difference, which the owner is asked about; `--same "f1: <why>"` says that it is none.
  - A finding that is called none rests the row until a second person answers: `co decision confirm P-0001/f1`, or with `--doubt "<why>"`,
    which asks the owner. `co decision show P-0001 --said` prints the findings with what was said of each.
  - A version before this one refuses `build/reader.toml` with `[order]`: take the table out before you go back to one.
