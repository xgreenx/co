- **`co run add` sends no test to a Mac of GitHub's any more.** Where a test starts a sandbox, it queues nothing and prints a
  message to the manager, ready to send, with the clone, the commit and the command that runs it on this machine:
  `--mac macos`. Files that are not committed are committed first. Runs that wait for GitHub's Mac at the update end there.
