- **A change of texts alone may go without the reviews that every other change needs.** `[[review.texts]]` in `routing.toml`
  names them, with `repo` and `globs`, as `["**/*.md"]`. A change whose every file they match, old names included, needs none
  of `always`: what its paths, its tags and the merge gate ask for stays. One other file, or a list of files that GitHub cuts
  short, brings `always` back. A rule for a repository whose merge gate asks for no review is refused, since nobody would read
  such a change.
