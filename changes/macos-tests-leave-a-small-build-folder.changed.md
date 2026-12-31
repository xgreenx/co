- **The tests of a version on macOS leave a small build folder.** They are built without incremental files, and of the
  repository's own packages only what the last build compiled stays. The folder's bound is 12 GB, in place of 30: where 8 GB
  are taken as a build begins, what was compiled goes first; the packages stay.
