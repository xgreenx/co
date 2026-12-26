- **The daemon brings each new version of `co` by itself** once `version.toml` names a row for it: `[next]` with `row =
  "T-0001/Menu"`. It calls `co version next`, links the request to that row in its own name and opens it to the reviewers.
  With every review in, it merges the request, but only the very commit that passed its trial, that changes the pin alone,
  and whose checks, checksum and signed record are right at that moment. `co pr hold`, a `changes` or a stop keeps it. A
  team lead hears what stops it. Each version that passes its look says how long its changes waited since their merge.
