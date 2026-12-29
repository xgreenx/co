- **A build that goes on while the daemon is replaced is not lost any more.** The new daemon took away the copy of the change in
  which that build still worked, for `co callers` in a clone as for a push. Each daemon's copies have names of their own now,
  and those of an earlier one go once its builds ended. A build of other people's code that failed meanwhile is tried once more.
