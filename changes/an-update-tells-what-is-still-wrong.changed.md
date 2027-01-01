- **`co update` says that a service did not restart only where it did not:** when `launchctl` runs out of its time, `co` looks
  at the process that launchd runs for the service, and tells what is still wrong with it. `launchctl` has a minute now, not
  30 seconds.
- **The application in Slack restarts only for a new version or a change of what it goes by:** its sandbox keeps it from
  noting that, so each update started it anew. `co update` notes it now, the sandbox's own file included, before it starts
  the application.
