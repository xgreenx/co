- **The request that mends a red main branch merges by itself.** Once its branch holds the red commit and it passed the check that is red there,
  it no longer waits for a passing run on the main branch. Where that check runs after a merge alone, or `stops_merges` is set, a person
  merges it as before.
