- **A trial of `co version` that fails says why:** the last 20 lines of the command on either output, and of the trial's
  own daemon and ringer. Until now a script that told its reason on its standard output left none.
- **The trial's checkout has GitHub's newest `main` as its `origin/main`,** also where the main checkout is behind.
- **The look of `co version` waits for the services that start anew:** a command of it that fails is tried again for a
  minute. Then the look stops and names the command with its last lines.
- **The trial runs with the git that `co version` finds on its `PATH`,** no longer with the system's own, which on
  macOS 15 is too old for `co`.
