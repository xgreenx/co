- **A request with rows of several members merges by a merge commit,** also where neither its merge line nor `co pr merge` says
  `--joint`. Each part keeps its commits on the main branch, and what the request joins counts as merged. A repository that allows no
  merge commit keeps its own way.
