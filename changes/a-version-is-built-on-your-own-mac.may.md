- **The daemon may build each version on your own Mac,** where GitHub has no program of it. `here = true` in `[next]`
  of `version.toml` has it build a commit of `main` beside its checks and try the program once they passed, in a turn of the
  queue, with a compiler of its own in the system's sandbox. A newer commit that passed meanwhile takes the turn of
  one that waits, and a way back need not wait for the build. The version is named `main-` and its commit, its request
  says that GitHub has no signed record of it, and it goes through trial, reviews, merge and look as any other. A
  version that does not compile, or whose build takes more than 24 GB of memory, stops the way as a failed trial does;
  a full disk, a lost network or a build that took too long is tried again, and two in a row are told. A run that was
  taken out of the queue is tried again too. The program brings two versions of Rust, the one that it was built with
  and the next one, and builds a commit that names either. A commit of any other waits for GitHub's program, and that
  is told once. Only the Mac that built a version can install it: another one, or this one without its folder of
  versions, says that it keeps no such program. The commands under `passed` run for it without `CO_VERSION`, since
  GitHub has no release of it: let one that acts on the release ask for that first. A program from before refuses the
  setting: take it out of `version.toml` before a way back to one.
