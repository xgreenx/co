- **A build of an index outlives the daemon:** it goes on over a restart, whatever changed, and the daemon that comes next
  takes its result. `co update` waits for no build, and leaves the program and the clippy of one that goes on in place.
- **A merge that changes nothing the daemon read no longer restarts it** once it read `docs/org.md`.
