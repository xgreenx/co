- **A push waits for no build that a command asked for.** `co callers` in a clone has the daemon build a commit that nobody
  built, and the lints and Clippy of a push to the same repository waited for its end. That build now stops for such a push,
  and for one that GitHub tells of to an open request of ours, and goes on in its folder afterwards. A commit whose index and
  list of tests the daemon keeps already is not built again.
