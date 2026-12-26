- **A member's `gh` read on the owner's login runs in the daemon.** `pr view`, `pr checks`, `pr list`, `issue`, `release` and
  `repo` reads and a `gh api` GET get their text from there, so `~/.config/gh/hosts.yml` can be closed to every other
  program. A member has 1,000 such reads in an hour, eight at once; it reads the accounts that the App is on, and public
  repositories. `gh` runs every other read itself, with the
  App's token once the login is closed to it.
