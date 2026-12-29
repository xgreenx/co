- **`gh pr ready` keeps a request a draft while a push to its branch is still checked,** and names the run. A draft that waits
  in line for its place is marked ready only after that push too.
- **`co pr join` asks once more right before its push.** Where the draft turned ready during the checks, or the request merged,
  closed or is about to merge, nothing is pushed, and the member reads what to do next.
