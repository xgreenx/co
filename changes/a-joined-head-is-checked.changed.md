- **`co pr join` sends nothing unchecked:** its commits go through the checks of a push, from the clone it is run in, and
  it waits for them. Where that wait is cut off, a message says that they are pushed, and the call that it printed then writes
  the text, tells the author and records the rows. While another push to that branch is still being checked, nothing is
  joined, and the run is named.
- **A push run whose folder is gone** refuses the push, and its commit counts as unchecked.
- **`co run list`** says of a push that was held back what refused it, with the check and its run.
