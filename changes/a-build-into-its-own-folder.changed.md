- **A run that names its own build folder is never told of for compiling packages of others again.** `--target-dir` and the like take
  the build out of the shared output, whose list of earlier builds says nothing of that folder.
