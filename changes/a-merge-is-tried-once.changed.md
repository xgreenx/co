- **A merge is tried once for each pair of commits:** the daemon keeps which base and head it tried for an open request,
  passes over the same two at the next event, and tries all others of a repository with one git instead of one for each.
