- **`co run add` sends no test to a Mac of GitHub's any more.** Where a test starts a sandbox, it queues nothing and prints a
  message to the manager, ready to send, with the clone, the commit and the command that runs it on this machine:
  `--commit <sha> --mac macos`. With `--mac` such a test is queued only where no sandbox holds whoever adds it. A run of `--commit` has git fetch that commit from the clone and takes nothing from
  the folder. It runs every test that its command names. It goes over a copy of its own, emptied before and after it, without the compiler's cache and with a folder
  of packages of its own, so it fetches and builds everything. In co's repository it finds the Clippy that `co` carries by
  the variable `TESTED_CLIPPY`. A test that macOS alone runs is known by its module
  `sandbox` too, not only by the words of the settings. Files that are not committed are committed first.
  `branch` and `jobs` of `[leaves.hosted."<owner>/<repository>"]` in `lanes.toml` do nothing and may go; `starts` stays. A
  run that waits for GitHub's Mac at the update hears no end from there: take it out with `co run out` and add it again.
