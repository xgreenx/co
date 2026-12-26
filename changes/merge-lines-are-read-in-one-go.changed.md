- **All merge lines that may merge by themselves are read together:** the daemon asks for the checks of 25 requests and the
  state of 5 in one call each, and once for all how the default branch stands. What merges is still read once more right
  before.
