- **A run of `co run add --commit` finds its programs in named folders alone:** `~/.cargo/bin` and `~/.foundry/bin`, each
  where `kept` of `[lock]` in `shell.toml` keeps it and all that its links lead to, Apple's compilers and macOS's own. A
  program that none of them holds ends the run and is named.
- **Of its caller's variables it gets the user, the language, the terminal and the time zone.** The run makes its
  temporary folder itself, and it goes with the run. The git that lays its files reads no user's settings. The output names the folders and each
  variable that it does not get; one that a test needs goes into `env` of `[copies]`. Without `[lock]` such a run takes
  its caller's, as before.
