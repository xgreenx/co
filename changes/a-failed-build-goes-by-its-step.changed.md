- **Whether a commit that did not build is read again** goes by the step that failed and by cargo's own messages, no longer
  by cargo's sentences: a new version of cargo changes no answer.
- **A build that something ended which may pass,** such as a package that did not come, is tried five times, with waits of 1,
  2, 4 and 8 hours. Then the reason says so. `co` no longer asks `index.crates.io` whether there is a network, so a mirror
  serves too.
