- **Code that a change adds has its traces too.** Where the index is of an earlier commit, `co callers` reads each file that
  differs since then, whoever changed it, and follows a new function through them to the first caller that the index knows.
- **A name that the code has twice** gets the traces of each, told apart by the path before the call, by the type or the
  module that the file names, or, where nothing tells, as unsure. One that only a test has besides counts once.
- **A name without a trace says why:** that it is newer than the index and no call of it was found, or which name above it is.
- **`co callers traces --all` prints 10,000 traces or 16 MiB at the most** and says how many it left out.
