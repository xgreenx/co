- **A push waits for no build that a command asked for.** `co callers` in a clone has the daemon build a commit that nobody
  built, and the lints and Clippy of a push to the same repository waited for its end. That build now stops for such a push,
  and for one that GitHub tells of to an open request of ours, and goes on in its folder afterwards. A commit whose index and
  list of tests the daemon keeps already is not built again.
- **A request whose base was cut off is built at once.** Where a push stopped the build of the commit that a request is
  compared with, its lints said until the end of the daemon's round that no commit before the branch has an index. The two are
  now built as soon as the push has its answer.
