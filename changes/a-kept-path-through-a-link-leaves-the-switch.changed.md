- **The lock refuses a `kept` of `[lock.readers]` that holds the lock's own switch behind a link too.** Before, such a
  path was taken, and nobody under the readers' lock could switch it off.
