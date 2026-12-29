- **A run is refused where it holds a commit that GitHub has in no branch, no tag and no request**, as it does what a stranger pushed
  over, also where the runs stay on this machine. What a branch or a tag of the repository or an open or merged request of its people
  holds goes on. So do commits that were made in the clone, unless a stranger's open request lists them. For another one of yours,
  `git push -o unchecked="<why>"` to a branch says whose it is.
- **A stranger's request that lists commits of your own branch or merged request stops none of your runs**, also without another
  machine and in a clone behind its branch: before a run is refused the clone gets the branches and tags it lacks, and none of its refs
  changes.
- **`co callers` hands over no change that holds a stranger's commit**, be it below the last one or of a closed request.
