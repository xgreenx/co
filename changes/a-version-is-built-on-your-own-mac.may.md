- **The daemon may build each version on your own Mac,** where GitHub has no program of it. `here = true` in `[next]`
  of `version.toml` has it build the newest commit of `main` as soon as the commit's checks passed, in a turn of the
  queue, with a compiler of its own in the system's sandbox. A newer commit that passed meanwhile takes the turn of
  one that waits, and a way back need not wait for the build. The version is named `main-` and its commit, its request
  says that GitHub has no signed record of it, and it goes through trial, reviews, merge and look as any other. A
  version that does not compile stops the way as a failed trial does; a full disk, a lost network, a build that took
  too long or a run that was taken out of the queue is tried again, and two in a row are told. A commit that names
  another version of Rust than the program that serves was built with is not built here: it waits for GitHub's
  program, and `build.log` beside the versions says so. Only the Mac that built a version can install it: another one,
  or this one without its folder of versions, says that it keeps no such program. The commands under `passed` run for
  it without `CO_VERSION`, since GitHub has no release of it: let one that acts on the release ask for that first. A
  program from before refuses the setting: take it out of `version.toml` before a way back to one.
