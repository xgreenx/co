- **How the checks of a pull request's head stand is read once for the whole daemon:** each of its parts and each member's
  command gets the answer that is kept, until GitHub tells of a push, a check or a suite. Where a repository's events do not
  come, each still asks GitHub, and so does a merge just before it merges.
- **A pull request that merges, closes or is made ready has its checks read no more at the same head;** another title or base
  has them read again.
