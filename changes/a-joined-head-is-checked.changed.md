- **`co pr join` sends nothing unchecked:** its commits go through the checks of a push, from the clone it is run in. Once
  a message says that they are pushed, the call that it printed writes the text, tells the author and records the rows. While
  another push to that branch is still being checked, nothing is joined, and the run is named.
- **A push run whose folder is gone** refuses the push, and its commit counts as unchecked.
- **`co run list`** says of a push that was held back what refused it, with the check and its run.
