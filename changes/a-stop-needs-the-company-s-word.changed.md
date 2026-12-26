- **`co run stop` ends a run only of a workflow the company names:** each `[[stops]]` row in `runs.toml` gives a
  repository and its workflows by file name, such as `repo = "acme/site"` and `workflows = ["ci.yml"]`. A repository
  named nowhere is refused before GitHub is asked; a run of a workflow not named, a release's say, is refused before
  anything is cancelled. `co run again` is unchanged.
