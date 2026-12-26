- **A plan is read once per change of its file:** the daemon's duties, the page and the commands take the parsed plan from
  the store, and one row is found without building all of them again.
- **The questions on a request read all changed files in one call to GitHub,** not one call for each file: 23 files take
  under two seconds instead of 25.
- **The task store's commits go to GitHub together:** the next push waits until 30 seconds after the one before and takes
  along what was written meanwhile. git's upkeep of the store runs once in 20 pushes, and a write starts no publisher while
  one is at work.
- **`co task list` names commits that wait** only once the oldest waited a minute.
