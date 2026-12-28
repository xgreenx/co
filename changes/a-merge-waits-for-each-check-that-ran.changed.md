- **A check called `ci` is a check like the others.** A request merges once the checks passed that its base branch requires
  at GitHub. Where the branch requires none, each check that ran must pass. Before, one called `ci` was enough there, and a
  red check beside it held nothing. To let a check fail without holding a merge, name the required ones in the branch's
  rules at GitHub, or in `runs.toml`: `required = ["tests"]` in the `[[main]]` row of the repository lies over GitHub's.
  Then a request into its default branch can also merge by itself where GitHub requires nothing.
