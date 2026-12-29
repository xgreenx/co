- **A test for macOS that the manager starts on a commit compiles only what changed.** Each pull request has a build
  folder of its own, which begins as a copy of that of the main branch and goes once the request is merged or closed. The
  log's first lines say what the run found there. A manager hears of a run that compiles packages of others again though
  its lock file, compiler and settings are the same. `co run anew <owner/repo> --request <n>`
  has the next one compile all from nothing.
- **Run a test once at the head of the main branch after this version serves:** nothing else fills its folder, and until
  then the first run of each pull request compiles everything.
