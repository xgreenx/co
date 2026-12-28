- **`second-look.toml` names files that only some roles read again after a push:** `[[only_read_by]]` with `files` and
  `roles`, also for a new file and one of `all_read`; with `roles = []` such a file calls nobody. An approve that names
  the file is called all the same. `[[always_read_by]]` names files whose change these roles always read. A role whose
  verdict nobody gives is refused.
