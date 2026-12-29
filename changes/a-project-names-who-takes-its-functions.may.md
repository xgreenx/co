- **Name the functions of other packages that run yours later,** as `[[entry]]` with `takes` in your `callers.toml`:
  `kind = "route"`, `takes = ["<package>::<function>"]`. The entry points of a framework that `co` does not know are then named
  as those of axum are. A row holds in place of ours for the functions that it names. Older versions refuse a file with it.
