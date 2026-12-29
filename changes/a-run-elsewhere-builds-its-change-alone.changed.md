- **A run on the build machine compiles what its change touches.** Where that machine has built a newer `main` than the
  branch stands on, the run is of both merged, as GitHub's checks are, and its log says so. Before, the branch took back what
  `main` had gained, and nearly every crate was built again. Where the two do not merge by themselves, the branch runs as it
  is.
