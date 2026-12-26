- **The settings may leave out `[app]`, `[launchd]` and `[board]`:** a company without them has valid settings. Without
  `[app]` no comment or commit is the App's, the board searches the owner's requests alone, and every unsigned note of
  the owner's is the owner's own. Without `[board]` its lists are empty and the blocking label is `blocking`. Without
  `[launchd]` the jobs' names begin with `co`, and nothing runs under them until a job is installed. An older `co` refuses
  settings without these tables.
