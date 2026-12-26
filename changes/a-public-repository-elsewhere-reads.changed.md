- **A member's `gh` reads public repositories of accounts the App is not installed on.** Where the owner's login is closed,
  `gh api repos/<owner>/<repo>/contents/…`, `gh pr diff`, `gh run list` and `gh search` there ended with gh's own
  `gh auth login`. They run with the App's reading token of an account it is installed on.
