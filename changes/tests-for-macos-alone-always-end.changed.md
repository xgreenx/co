- **The tests that macOS alone runs have 15 minutes together.** Past that `co version next --fence-tests` ends them, names those
  that had not ended among the failed ones, and the queue goes on.
- **What these tests start ends with them,** also in a group of its own, and also where `co run out` takes the run out.
- **`co version next --fence-tests` has the daemon run them,** also at a commit that they ran at before, and names the files that
  their result will stand in. Typed in a session of Claude Code it ran them inside it, where those that start a sandbox failed.
