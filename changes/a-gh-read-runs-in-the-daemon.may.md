- **A member's `gh` read on the owner's login runs in the daemon.** `pr view`, `pr checks`, `pr list`, `issue`, `release` and
  `repo` reads and a `gh api` GET get their text from there, so `~/.config/gh/hosts.yml` can be closed to every other
  program. It reads the accounts that the App is on, and public repositories; `gh` runs every other read itself, with the
  App's token once the login is closed to it. Eight reads of a member run at once, and the next waits for a place.
- **`[reads]` in `build/budget.toml`** says how much of the login the members may take: `an_hour`, the reads of a member in an
  hour, and `left`, the calls that members leave (1,000 each without a word there). A read past one of them runs, and the
  member and a team lead hear of it; with `stops = true` it is refused.
