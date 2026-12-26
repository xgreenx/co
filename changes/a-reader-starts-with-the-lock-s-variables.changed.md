- **A command under the reading lock starts with the variables of `[lock] vars` too,** as one under the whole lock does,
  so `aws`, `kubectl` and `docker` read the files the lock leaves them in place of their own, which may stand closed.
