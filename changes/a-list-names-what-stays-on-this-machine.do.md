- **From this version on, unpushed work and hidden branches of your public repositories go to `machine` too.** `repositories`,
  `unpushed` and `guarded` under `[leaves]` of `lanes.toml` hold nothing back any more: take them out. Where something has to stay
  on this machine, take the line `machine` out before the update, and write it back with the list `here`.
- **Name in `here` the repositories whose runs stay on this machine.** The runs of every other one go to `machine`, those of a
  private one too. Before you add the line, give each of your private repositories a recipe in `guest/private/` of the build
  server and run its `setup.sh`: a private one without a recipe is refused there, and one with a key in its files, those of its
  `main` too, runs here. Without the line private repositories stay here. `--public` and GitHub's machines still take no private
  repository, no branch of `unseen` and no commit without a branch.
