- **The tests for macOS alone never hold up a version:** they begin while no build of one waits or goes on, and a build that
  has to wait for a place ends them. A test that failed starts no new run by itself: only a change of these tests, or of what
  they answer for, does.
