- **A commit that names one file at very many paths is refused in moments:** git looks up the size of each file once, not
  once for each path, before a checkout for the call graph or the lints.
