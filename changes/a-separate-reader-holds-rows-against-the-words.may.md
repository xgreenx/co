- **A separate reader holds a large or risky row against the owner's words before anybody takes it.** It works with `asks_word = true` in
  `build/routing.toml` and the table `[order]` in `build/reader.toml`.
  - It reads each row that an order is behind and that has `points` or more, that names a path whose changes a security auditor reviews, or
    that names a path of `[order.seen]`, by repository. A row whose text changes is read again.
  - It is one call to a model without a tool, for `dollars` at the most, out of `dollars_a_day`. After two tries without an answer the row
    goes on, and its lead hears that nobody read it. Where no try can be made, since the day's dollars are spent or nobody is signed in,
    the row rests until one can, and its lead hears why.
  - Whoever gave the word on the row hears what it found, each with the owner's sentence. `co decision word P-0001 --row T-0001/Menu
    --otherwise "f1: <what comes instead>; why: <why>"` makes it a difference, which the owner is asked about; `--otherwise "f1: d1"` says
    that a difference which stands there on the same sentence says it already; `--same "f1: <why>"` says that it is none.
  - A finding without its answer rests the row, one in work too, and keeps its request from the approve and the merge. A change of the
    text answers none of a row in work, and a reading that fails answers none of any row.
  - The last two answers rest the row until a second person answers: `co decision confirm P-0001/f1`, or with `--doubt "<why>"`,
    which asks the owner. `co decision show P-0001 --said` prints the findings with what was said of each.
  - Where `build/reader.toml` does not read, no further row is read, and what was found stays.
  - A version before this one refuses `build/reader.toml` with `[order]`: take the table out before you go back to one.
