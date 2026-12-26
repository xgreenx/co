- **All merge lines that may merge by themselves are read in one go:** the daemon asks for their checks and their state
  together, and once for all of them how the default branch stands. What merges is still read once more right before.
