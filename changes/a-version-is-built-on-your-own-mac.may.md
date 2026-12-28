- **The daemon may build each version on your own Mac,** where GitHub has no program of it. `here = true` in `[next]` of
  `version.toml` has it build the newest commit of `main` as soon as the commit's checks passed, in a turn of the queue, with
  a compiler of its own in the system's sandbox. A newer commit that passed meanwhile takes the turn of one that waits. The
  version is named `main-` and its commit, its request says that GitHub has no signed record of it, and it goes through trial,
  reviews, merge and look as any other. A version that does not compile stops the way as a failed trial does; a full disk, a
  lost network or a run that was taken out of the queue is tried again. The commands under `passed` act on GitHub's release
  and are left out for it. A program from before refuses the setting: take it out of `version.toml` before a way back to one.
