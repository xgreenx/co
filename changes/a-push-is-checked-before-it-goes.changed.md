- **`git push` has its commit checked before it sends a branch,** where another machine takes the runs of the repository. It
  waits for the run of the queue that checks the commit, says which check it waits for, and prints in the same call what
  Clippy found, what the lints found, each test that failed, the ways to the changed code, and whether the commit was pushed.
  All checks run, also where the first one fails. It succeeds only once the commit is pushed, so `git push && gh pr create`
  works.
- **A push that is cut off goes on,** also where a session ends its call with all that descends from it, and a message tells
  its end to the member who started it. Who read the end in the call gets no message.
- **`co pr join` and `co pr design` wait for the checks of their push too,** and then end in the same call.
- **A newer push takes the place of the one under way,** and names each branch that nothing sends any more.
- **A forced push that was checked overwrites no commit that came to the branch meanwhile.**
- **`co pr diff` tells a reviewer what passed on the commit before its push,** or why it went unchecked.
- **A push whose checks had nothing to run says so,** to its member and to a reviewer.
- **The settings of a new company let the queue start Clippy.**
- **A push that is to be checked takes no `git -c` and no address with a sign-in in it,** since the queue writes its words
  down. A sign-in belongs into git's credential helper, a setting into the clone.
