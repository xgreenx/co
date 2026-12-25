- **A request whose base branch was deleted holds up no other:** the daemon still tries the merges of every other request
  of that repository at once. Until now one such branch failed the look at all of them, with a warning in the log.
