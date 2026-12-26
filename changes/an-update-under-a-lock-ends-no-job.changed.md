- **`co update` under a lock ends no job that it could not start again.** A job that launchd holds to the old binary has to
  be loaded anew, which no program inside a sandbox may do. It now stays as it is, and the update says to run it from a
  session or a terminal outside the lock.
- **`co settings check` asks for a rule that closes the path:** a path from the root has two slashes in it, as Claude Code
  reads one with a single slash from the settings' folder.
