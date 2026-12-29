- **A check that GitHub never started holds a merge until somebody read it**, as a failed one does: `co pr merge --read`.
  `co` tells such a job by its fields, whatever GitHub writes on it, and names it `never started`. Before, a job stopped for
  billing held no merge.
- **`co run again` reads the workflows and actions as YAML.** One that names `triggering_actor` in a comment or a title is no
  reason to refuse any more. An expression that takes a field of `github` by a computed name is one now.
- **Whether a branch is guarded and which request brought a commit** come from GitHub's own fields, no longer from its
  sentences or the first line of a commit.
