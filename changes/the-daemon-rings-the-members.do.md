- **Take the version whose trial asks a daemon to ring first, and this one after it.** An older version tries this one by
  `co msg ring` and refuses it.
- **`co msg ring` rings nobody and only stays,** so that a job of launchd that runs it does not start over and over. Let the job run
  through this update: a ringer of the version before holds a lock, and while it runs the daemon rings nobody and says so in its
  log. After the update, unload the job and remove its file.
