- **Name in `here` under `[leaves]` of `lanes.toml` the repositories whose runs stay on this machine.** The runs of every other one
  go to `machine`, those of a private one and work that is not pushed too. Before you add the line, give each of your private
  repositories a recipe in `guest/private/` of the build server and run its `setup.sh`: a private one without a recipe is refused
  there, and one with a key in its files, those of its `main` too, runs here. Without the line private repositories stay here.
  `repositories`, `unpushed` and `guarded` are read no more: take them out. `--public` and GitHub's machines still take no
  private repository, no branch of `unseen` and no commit without a branch.
