- **A merge line with `--by-itself` may be sent as soon as its request is ready.** While a review is missing or asks for
  changes, or after a push, it waits and nobody is told. `wait` in `[gate.merge.self]` gives its author time to read the
  last review.
