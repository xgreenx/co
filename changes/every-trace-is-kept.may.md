- **`co callers traces` prints every trace** between what a change changes and the commands, hooks, duties, routes and files
  that reach it, one on a line, with how many there are. Past ten it prints the shortest from each entry point and the
  command for the rest. Names that call each other in a circle stand below.
- **The daemon keeps the traces of each request under review,** once its head has an index, also after the merge.
  `co callers traces <link>` prints them.
- **`co callers of` leaves no changed name out for want of time,** and follows a call that the change adds between two
  functions it leaves as they are.
- **The daemon keeps the indexes of each repository** whose workflow `callers.yml` ran, and takes none from a run of a fork.
