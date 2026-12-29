- **`ask-in-loop` names no loop that has to ask in turn, or that asks nobody:**
  - A write to a chain, the wait for it, and a read of an item right before the call that writes it. A function that reads and
    writes by itself is still named.
  - A call between a failed try and the `sleep` before the next one.
  - A type or a macro of a package, what `?` does with an error, and a value that is only handed to another package.
  - A package is judged by the `Cargo.lock` of the crate's own workspace, not by those of the repository's other ones.
  - `ruint` asks nobody, and of Playwright `goto` alone asks.
- **It names a loop that waits by `block_on`,** as one that waits by `.await`.
