- **A merge asks about each part that its head holds:** whether a member holds it, and whether its task asks the owner about each
  merge.
- **The head tells whether a request is a joint one:** it carries rows that several members took, or holds a commit of another
  request that has not merged and that its description links. A person merges it, by a merge commit, and its merge line says so. `--joint` is gone from
  `co msg send --merge` and from `co pr merge`; a stored merge line that has it still reads.
