- **The request that mends a red main branch merges by itself.** Its author names the red run, by `co pr says <link> --mends <run>`. Once its
  branch holds the red commit and it passed the check that is red there, it no longer waits for a passing run on the main branch. Every
  other request waits as before. Where that check runs after a merge alone, where `stops_merges` is set, and where no `[[main]]` row names
  the workflow, a person merges it.
