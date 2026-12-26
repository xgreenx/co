- **A member's `gh` read on the owner's login runs in the daemon.** `pr view`, `pr checks`, `pr list`, `issue`, `release` and
  `repo` reads and a `gh api` GET of a repository or of its parts by name get their text from there, so
  `~/.config/gh/hosts.yml` can be closed to every other program. It reads the accounts that the App is on, and public
  repositories; `gh` runs every other read itself, with the App's token once the login is closed to it.
- **`co github` shows the reads of each member on the owner's login,** as `member <name>` beside the daemon's own parts.
